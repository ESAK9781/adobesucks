//! The PDF "Nuke" pipeline.
//!
//! Rasterizes every page of a (possibly locked / DRM'd / XFA-polluted) PDF and
//! rebuilds a pristine PDF from scratch, then re-attaches clean interactive
//! AcroForm fields at their original positions:
//!
//! 1. Load (and decrypt with the empty user password if needed).
//! 2. Snapshot every AcroForm field.
//! 3. Remove every widget from the pages except already-signed signatures
//!    (whose visuals are baked into the raster), so values are not
//!    double-rendered under the restored interactive fields.
//! 4. Rasterize every page with `hayro` at `opts.dpi`.
//! 5. Write a brand-new PDF with `pdf_writer`: one JPEG image per page, same
//!    page size in points. No XFA, JS, `/Perms`, `/Encrypt` or other baggage.
//! 6. Re-add the snapshotted fields (values restored, ReadOnly cleared) and
//!    unsigned signature blocks via [`crate::forms::add_form_field`].

use crate::pages::{
    as_dict_any, dict_get, dict_get_array, dict_get_i64, dict_get_name, page_annots, page_boxes,
    page_ids, page_rotation, set_page_annots, MAX_DEPTH,
};
use crate::types::*;
use crate::PdfDocument;
use lopdf::{Dictionary, Document, Object};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};
use std::collections::HashSet;
use std::path::Path;

const FF_READ_ONLY: u32 = 1 << 0;

/// Geometry of an original page, used to map field rectangles onto the
/// rebuilt page (whose origin is the crop box corner, rotation applied).
#[derive(Debug, Clone, Copy)]
struct PageGeom {
    crop: PdfRect,
    rotation: i32,
}

/// Classification of a widget annotation (looking up inherited field attrs).
struct WidgetClass {
    is_widget: bool,
    ft: Option<Vec<u8>>,
    ff: u32,
    signed: bool,
}

const FF_PUSHBUTTON: u32 = 1 << 16;

fn classify_annot(doc: &Document, annot: &Object) -> WidgetClass {
    let mut class = WidgetClass { is_widget: false, ft: None, ff: 0, signed: false };
    let Some(dict) = as_dict_any(crate::pages::resolve(doc, annot)) else {
        return class;
    };
    class.is_widget = dict_get_name(doc, dict, b"Subtype").as_deref() == Some(b"Widget");
    if !class.is_widget {
        return class;
    }
    let mut current: Option<&Dictionary> = Some(dict);
    let mut ff: Option<u32> = None;
    let mut v: Option<&Object> = None;
    let mut seen = HashSet::new();
    let mut depth = 0;
    while let Some(d) = current {
        depth += 1;
        if depth > MAX_DEPTH {
            break;
        }
        if class.ft.is_none() {
            class.ft = dict_get_name(doc, d, b"FT");
        }
        if ff.is_none() {
            ff = dict_get_i64(doc, d, b"Ff").map(|x| x as u32);
        }
        if v.is_none() {
            v = dict_get(doc, d, b"V");
        }
        let parent = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        current = match parent {
            Some(pid) if seen.insert(pid) => doc.objects.get(&pid).and_then(as_dict_any),
            _ => None,
        };
    }
    class.ff = ff.unwrap_or(0);
    class.signed = class.ft.as_deref() == Some(b"Sig")
        && v.and_then(as_dict_any).map(|vd| vd.has(b"Contents") || vd.has(b"ByteRange")).unwrap_or(false);
    class
}

fn is_pushbutton(class: &WidgetClass) -> bool {
    class.ft.as_deref() == Some(b"Btn") && class.ff & FF_PUSHBUTTON != 0
}

/// Whether the widget should stay on the page during rasterization.
fn keep_widget_for_raster(class: &WidgetClass, opts: &NukeOptions) -> bool {
    if !class.is_widget {
        return true;
    }
    if class.signed {
        return opts.preserve_signed_signatures;
    }
    // Push buttons carry no value; bake their visual (their JS is dropped anyway).
    is_pushbutton(class)
}

/// Does the field subtree rooted at `obj` contain a signed signature widget?
fn subtree_has_signed_sig(doc: &Document, obj: &Object, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let Some(dict) = as_dict_any(crate::pages::resolve(doc, obj)) else {
        return false;
    };
    match dict_get_array(doc, dict, b"Kids") {
        Some(kids) if !kids.is_empty() => kids.iter().any(|k| subtree_has_signed_sig(doc, k, depth + 1)),
        _ => {
            let c = classify_annot(doc, obj);
            // Terminal fields may lack /Subtype /Widget when the widget is separate.
            c.signed || {
                let ft_sig = dict_get_name(doc, dict, b"FT").as_deref() == Some(b"Sig");
                ft_sig
                    && dict_get(doc, dict, b"V")
                        .and_then(as_dict_any)
                        .map(|vd| vd.has(b"Contents") || vd.has(b"ByteRange"))
                        .unwrap_or(false)
            }
        }
    }
}

/// Remove non-preserved widgets from every page and prune `/AcroForm /Fields`
/// down to signed signature fields. Also drops XFA & JS so nothing dynamic
/// interferes with rasterization.
fn strip_widgets_for_raster(doc: &mut Document, opts: &NukeOptions) -> PdfResult<()> {
    for pid in page_ids(doc) {
        let annots = page_annots(doc, pid);
        if annots.is_empty() {
            continue;
        }
        let kept: Vec<Object> = annots
            .iter()
            .filter(|a| keep_widget_for_raster(&classify_annot(doc, a), opts))
            .cloned()
            .collect();
        if kept.len() != annots.len() {
            set_page_annots(doc, pid, kept)?;
        }
    }

    let acro_info = doc.catalog().ok().and_then(|cat| {
        let raw = cat.get(b"AcroForm").ok()?;
        let acro_ref = raw.as_reference().ok();
        let acro = as_dict_any(crate::pages::resolve(doc, raw))?.clone();
        Some((acro_ref, acro))
    });
    if let Some((acro_ref, mut acro)) = acro_info {
        let fields = dict_get_array(doc, &acro, b"Fields").cloned().unwrap_or_default();
        let kept: Vec<Object> = if opts.preserve_signed_signatures {
            fields.into_iter().filter(|f| subtree_has_signed_sig(doc, f, 0)).collect()
        } else {
            Vec::new()
        };
        acro.set("Fields", Object::Array(kept));
        acro.remove(b"XFA");
        acro.remove(b"NeedAppearances");
        match acro_ref {
            Some(id) if doc.objects.contains_key(&id) => {
                doc.objects.insert(id, Object::Dictionary(acro));
            }
            _ => {
                doc.catalog_mut()?.set("AcroForm", Object::Dictionary(acro));
            }
        }
    }
    if let Ok(cat) = doc.catalog_mut() {
        cat.remove(b"OpenAction");
        cat.remove(b"AA");
    }
    Ok(())
}

/// Map a rectangle from original page user space into the rebuilt page's
/// space (origin at crop-box corner, page rotation baked in).
fn map_rect(r: &PdfRect, g: &PageGeom) -> PdfRect {
    let w = g.crop.width();
    let h = g.crop.height();
    let tx = |x: f32, y: f32| -> (f32, f32) {
        let (x, y) = (x - g.crop.x1, y - g.crop.y1);
        match g.rotation {
            90 => (y, w - x),
            180 => (w - x, h - y),
            270 => (h - y, x),
            _ => (x, y),
        }
    };
    let (ax, ay) = tx(r.x1, r.y1);
    let (bx, by) = tx(r.x2, r.y2);
    PdfRect::new(ax, ay, bx, by)
}

fn rgba_to_jpeg(page: &RenderedPage, quality: u8) -> PdfResult<Vec<u8>> {
    let mut rgb = Vec::with_capacity((page.width * page.height * 3) as usize);
    for px in page.rgba.as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
    }
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
    enc.encode(&rgb, page.width, page.height, image::ExtendedColorType::Rgb8)
        .map_err(|e| PdfError::Nuke(format!("JPEG encoding failed: {e}")))?;
    Ok(out)
}

/// Build a fresh PDF whose pages each show one full-bleed JPEG image.
/// `pages` is a list of `(width_pt, height_pt, jpeg_bytes, px_w, px_h)`.
pub(crate) fn build_image_pdf(pages: &[(f32, f32, Vec<u8>, u32, u32)]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let tree_id = Ref::new(2);
    let mut next = 3;
    let mut alloc = || {
        let r = Ref::new(next);
        next += 1;
        r
    };
    let mut page_refs = Vec::with_capacity(pages.len());
    let mut items = Vec::with_capacity(pages.len());
    for _ in pages {
        let (p, c, i) = (alloc(), alloc(), alloc());
        page_refs.push(p);
        items.push((p, c, i));
    }
    pdf.catalog(catalog_id).pages(tree_id);
    pdf.pages(tree_id).kids(page_refs.iter().copied()).count(pages.len() as i32);
    for ((w, h, jpeg, pw, ph), (page_id, content_id, image_id)) in pages.iter().zip(items) {
        let mut image = pdf.image_xobject(image_id, jpeg);
        image.filter(Filter::DctDecode);
        image.width(*pw as i32);
        image.height(*ph as i32);
        image.color_space().device_rgb();
        image.bits_per_component(8);
        image.finish();

        let mut page = pdf.page(page_id);
        page.parent(tree_id);
        page.media_box(Rect::new(0.0, 0.0, *w, *h));
        page.contents(content_id);
        page.resources().x_objects().pair(Name(b"Im0"), image_id);
        page.finish();

        let mut c = Content::new();
        c.save_state();
        c.transform([*w, 0.0, 0.0, *h, 0.0, 0.0]);
        c.x_object(Name(b"Im0"));
        c.restore_state();
        pdf.stream(content_id, &c.finish());
    }
    pdf.finish()
}

const FF_RADIO: u32 = 1 << 15;
const FF_NO_TOGGLE_TO_OFF: u32 = 1 << 14;

/// Combine standalone radio widgets that share a name (as created by
/// [`crate::forms::add_form_field`]) into proper radio groups: one parent
/// field with `/Kids`, so viewers treat the buttons as mutually exclusive.
pub(crate) fn group_radio_fields(doc: &mut Document) -> PdfResult<()> {
    let Some(acro_ref) = doc.catalog()?.get(b"AcroForm").ok().and_then(|o| o.as_reference().ok()) else {
        return Ok(());
    };
    let fields = match doc.get_dictionary(acro_ref).ok().and_then(|a| dict_get_array(doc, a, b"Fields")) {
        Some(f) => f.clone(),
        None => return Ok(()),
    };
    // name -> widget ids, in first-seen order
    let mut groups: Vec<(String, Vec<lopdf::ObjectId>)> = Vec::new();
    for f in &fields {
        let Ok(id) = f.as_reference() else { continue };
        let Some(d) = doc.objects.get(&id).and_then(as_dict_any) else { continue };
        let is_radio = dict_get_name(doc, d, b"FT").as_deref() == Some(b"Btn")
            && dict_get_i64(doc, d, b"Ff").map(|v| v as u32 & FF_RADIO != 0).unwrap_or(false)
            && !d.has(b"Kids");
        if !is_radio {
            continue;
        }
        let Some(name) = crate::pages::dict_get_text(doc, d, b"T") else { continue };
        match groups.iter_mut().find(|(n, _)| *n == name) {
            Some((_, ids)) => ids.push(id),
            None => groups.push((name, vec![id])),
        }
    }
    if groups.is_empty() {
        return Ok(());
    }
    let mut replace: std::collections::HashMap<lopdf::ObjectId, Option<lopdf::ObjectId>> = Default::default();
    for (name, ids) in groups {
        let mut selected: Option<Vec<u8>> = None;
        let mut ff = FF_RADIO | FF_NO_TOGGLE_TO_OFF;
        for id in &ids {
            if let Some(d) = doc.objects.get(id).and_then(as_dict_any) {
                ff |= dict_get_i64(doc, d, b"Ff").unwrap_or(0) as u32;
                if let Some(state) = dict_get_name(doc, d, b"AS")
                    && state != b"Off" && selected.is_none() {
                        selected = Some(state);
                    }
            }
        }
        let mut parent = Dictionary::new();
        parent.set("FT", Object::Name(b"Btn".to_vec()));
        parent.set("Ff", ff as i64);
        parent.set("T", lopdf::text_string(&name));
        parent.set("V", Object::Name(selected.unwrap_or_else(|| b"Off".to_vec())));
        parent.set("Kids", Object::Array(ids.iter().map(|&i| Object::Reference(i)).collect()));
        let parent_id = doc.add_object(Object::Dictionary(parent));
        for (i, id) in ids.iter().enumerate() {
            if let Ok(d) = doc.get_dictionary_mut(*id) {
                for k in [&b"T"[..], b"FT", b"Ff", b"V", b"DV"] {
                    d.remove(k);
                }
                d.set("Parent", Object::Reference(parent_id));
            }
            replace.insert(*id, (i == 0).then_some(parent_id));
        }
    }
    let new_fields: Vec<Object> = fields
        .into_iter()
        .filter_map(|f| match f.as_reference().ok().and_then(|id| replace.get(&id).copied()) {
            Some(Some(pid)) => Some(Object::Reference(pid)),
            Some(None) => None,
            None => Some(f),
        })
        .collect();
    let acro = doc.get_dictionary_mut(acro_ref)?;
    acro.set("Fields", Object::Array(new_fields));
    Ok(())
}

fn field_has_value(f: &FormFieldInfo) -> bool {
    match f.kind {
        FormFieldKind::Checkbox | FormFieldKind::Radio => f.is_checked,
        _ => f.value.as_deref().map(|v| !v.is_empty()).unwrap_or(false),
    }
}

/// Run the Nuke pipeline over raw PDF bytes.
pub fn nuke_pdf_bytes(bytes: &[u8], source_path: Option<&Path>, opts: &NukeOptions) -> PdfResult<(Vec<u8>, NukeReport)> {
    if !opts.dpi.is_finite() || opts.dpi <= 0.0 {
        return Err(PdfError::Nuke(format!("invalid DPI {}", opts.dpi)));
    }
    if let Some(p) = source_path {
        log::info!("Nuking {}", p.display());
    }
    let mut report = NukeReport::default();

    // a) Load + decrypt / strip locks.
    let mut doc = Document::load_mem(bytes)?;
    if doc.is_encrypted() || doc.was_encrypted() || doc.trailer.has(b"Encrypt") {
        crate::security::strip_all_restrictions(&mut doc)
            .map_err(|e| PdfError::Nuke(format!("cannot decrypt input: {e}")))?;
        report.warnings.push("Input was encrypted; decrypted with empty user password".into());
    }
    let page_count = doc.get_pages().len();
    if page_count == 0 {
        return Err(PdfError::Nuke("document has no pages".into()));
    }
    let geoms: Vec<PageGeom> = page_ids(&doc)
        .into_iter()
        .map(|pid| PageGeom { crop: page_boxes(&doc, pid).1, rotation: page_rotation(&doc, pid) })
        .collect();

    // b/c) Snapshot & classify fields.
    let fields = crate::forms::extract_form_fields(&doc);
    let mut restore_fields: Vec<FormFieldInfo> = Vec::new();
    let mut restore_sigs: Vec<FormFieldInfo> = Vec::new();
    for f in fields {
        match f.kind {
            FormFieldKind::Signature if f.is_signed => {
                if opts.preserve_signed_signatures {
                    report.signed_signatures_preserved += 1;
                }
            }
            FormFieldKind::Signature => restore_sigs.push(f),
            FormFieldKind::Button => {}
            _ => {
                let mut f = f;
                f.flags &= !FF_READ_ONLY;
                f.is_readonly = false;
                restore_fields.push(f);
            }
        }
    }
    if geoms.iter().any(|g| g.rotation != 0) && !(restore_fields.is_empty() && restore_sigs.is_empty()) {
        report
            .warnings
            .push("Some pages are rotated; restored fields were repositioned onto the upright page".into());
    }

    // c) Remove widgets so values aren't double-baked.
    strip_widgets_for_raster(&mut doc, opts)?;
    let mut stripped = Vec::new();
    doc.save_to(&mut stripped)?;
    drop(doc);

    // d/e) Rasterize and rebuild.
    let scale = opts.dpi / 72.0;
    let mut pages = Vec::with_capacity(page_count);
    for i in 0..page_count {
        let rendered = crate::render::render_page_from_bytes(&stripped, i, scale)?;
        let jpeg = rgba_to_jpeg(&rendered, opts.jpeg_quality)?;
        pages.push((rendered.page_width_pt, rendered.page_height_pt, jpeg, rendered.width, rendered.height));
    }
    report.pages_nuked = pages.len();
    let clean = build_image_pdf(&pages);

    // f) Restore fields.
    let mut out = Document::load_mem(&clean)?;
    let restore = |out: &mut Document, f: &FormFieldInfo, warnings: &mut Vec<String>| -> bool {
        let Some(g) = geoms.get(f.page_index) else {
            warnings.push(format!("Field '{}' references missing page {}", f.name, f.page_index));
            return false;
        };
        let mut f = f.clone();
        f.rect = map_rect(&f.rect, g);
        match crate::forms::add_form_field(out, &f) {
            Ok(()) => true,
            Err(e) => {
                warnings.push(format!("Failed to restore field '{}': {e}", f.name));
                false
            }
        }
    };
    if opts.restore_form_fields {
        for f in &restore_fields {
            if restore(&mut out, f, &mut report.warnings) {
                report.form_fields_restored += 1;
                if field_has_value(f) {
                    report.field_values_restored += 1;
                }
            }
        }
    }
    if opts.restore_unsigned_signatures {
        for f in &restore_sigs {
            let mut sig = f.clone();
            sig.value = None;
            sig.flags &= !FF_READ_ONLY;
            sig.is_readonly = false;
            if restore(&mut out, &sig, &mut report.warnings) {
                report.unsigned_signatures_restored += 1;
            }
        }
    }

    group_radio_fields(&mut out)?;

    // g) Serialize.
    let mut final_bytes = Vec::new();
    out.save_to(&mut final_bytes)?;
    Ok((final_bytes, report))
}

/// Nuke a PDF file on disk, writing `<stem>_nuked.pdf` (or `opts.output_path`).
pub fn nuke_pdf_file(input: &Path, opts: &NukeOptions) -> PdfResult<NukeReport> {
    let bytes = std::fs::read(input)?;
    let (out_bytes, mut report) = nuke_pdf_bytes(&bytes, Some(input), opts)?;
    let out_path = opts.output_path.clone().unwrap_or_else(|| {
        let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
        let parent = input.parent().unwrap_or_else(|| Path::new("."));
        parent.join(format!("{stem}_nuked.pdf"))
    });
    std::fs::write(&out_path, out_bytes)?;
    report.output_path = Some(out_path);
    Ok(report)
}

/// Nuke an already-loaded document, returning a new document.
pub fn nuke_document(doc: &PdfDocument, opts: &NukeOptions) -> PdfResult<(PdfDocument, NukeReport)> {
    let (bytes, report) = nuke_pdf_bytes(&doc.raw_bytes, doc.source_path.as_deref(), opts)?;
    let new_doc = PdfDocument::from_bytes(bytes)?;
    Ok((new_doc, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::pages::test_util::*;

    fn fast_opts() -> NukeOptions {
        NukeOptions { dpi: 50.0, jpeg_quality: 70, ..Default::default() }
    }

    fn field<'a>(fields: &'a [FormFieldInfo], name: &str) -> &'a FormFieldInfo {
        fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("field {name} missing"))
    }

    #[test]
    fn nukes_form_pdf_and_restores_fields() {
        let input = fixtures::make_form_pdf().unwrap();
        let (out, report) = nuke_pdf_bytes(&input, None, &fast_opts()).unwrap();
        assert_eq!(report.pages_nuked, 1);
        assert_eq!(report.signed_signatures_preserved, 1);
        assert_eq!(report.unsigned_signatures_restored, 2);
        assert_eq!(report.form_fields_restored, 7);
        // 6 fields carry values (OptionalNotice is unchecked).
        assert_eq!(report.field_values_restored, 6);

        let doc = Document::load_mem(&out).unwrap();
        let fields = crate::forms::extract_form_fields(&doc);
        assert_eq!(fields.len(), 9);
        assert_eq!(field(&fields, "FullName").value.as_deref(), Some("Alex Rivera"));
        assert_eq!(field(&fields, "Priority").value.as_deref(), Some("High"));
        assert_eq!(field(&fields, "Priority").kind, FormFieldKind::Dropdown);
        assert!(field(&fields, "AgreeTerms").is_checked);
        assert!(!field(&fields, "OptionalNotice").is_checked);
        assert!(field(&fields, "Notes").is_multiline);
        let sig = field(&fields, "ReviewerSig");
        assert_eq!(sig.kind, FormFieldKind::Signature);
        assert!(!sig.is_signed);
        assert!((sig.rect.x1 - 48.0).abs() < 0.01 && (sig.rect.y2 - 226.0).abs() < 0.01);
        // Signed signature is baked, not an interactive field.
        assert!(fields.iter().all(|f| f.name != "ApproverSig"));
    }

    #[test]
    fn output_is_pristine() {
        let input = fixtures::make_locked_pdf().unwrap();
        let (out, _) = nuke_pdf_bytes(&input, None, &fast_opts()).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let cat = doc.catalog().unwrap();
        assert!(!cat.has(b"Perms"));
        assert!(!doc.trailer.has(b"Encrypt"));
        let sec = crate::security::inspect_security(&doc);
        assert!(!sec.has_doc_mdp_lock && !sec.has_usage_rights_drm && !sec.is_encrypted);
        assert_eq!(sec.readonly_form_fields, 0);
        let s = String::from_utf8_lossy(&out);
        assert!(!s.contains("/XFA") && !s.contains("/JavaScript") && !s.contains("/UR3"));
    }

    #[test]
    fn locked_pdf_fields_become_editable() {
        let input = fixtures::make_locked_pdf().unwrap();
        let (out, report) = nuke_pdf_bytes(&input, None, &fast_opts()).unwrap();
        assert_eq!(report.signed_signatures_preserved, 1);
        let doc = Document::load_mem(&out).unwrap();
        let fields = crate::forms::extract_form_fields(&doc);
        assert!(fields.iter().all(|f| !f.is_readonly));
        assert_eq!(field(&fields, "Department").value.as_deref(), Some("Cyber Operations Division"));
    }

    #[test]
    fn preserves_page_dimensions() {
        let mut src = make_doc_sized(&["A", "B", "C"], 300.0, 500.0);
        let bytes = save(&mut src);
        let (out, report) = nuke_pdf_bytes(&bytes, None, &fast_opts()).unwrap();
        assert_eq!(report.pages_nuked, 3);
        let doc = Document::load_mem(&out).unwrap();
        let infos = crate::pages::list_page_infos(&doc);
        assert_eq!(infos.len(), 3);
        for i in infos {
            assert!((i.width_pt - 300.0).abs() < 0.01 && (i.height_pt - 500.0).abs() < 0.01);
        }
    }

    #[test]
    fn signed_signature_visual_is_baked_and_values_not_double_baked() {
        let input = fixtures::make_form_pdf().unwrap();
        let mut opts = fast_opts();
        opts.restore_form_fields = false;
        opts.restore_unsigned_signatures = false;
        opts.dpi = 72.0;
        let (out, report) = nuke_pdf_bytes(&input, None, &opts).unwrap();
        assert_eq!(report.form_fields_restored, 0);
        assert_eq!(report.unsigned_signatures_restored, 0);
        let doc = Document::load_mem(&out).unwrap();
        assert!(crate::forms::extract_form_fields(&doc).is_empty());

        let page = crate::render::render_page_from_bytes(&out, 0, 1.0).unwrap();
        let px = |x: f32, y_pdf: f32| {
            let (x, y) = (x as u32, (792.0 - y_pdf) as u32);
            let i = ((y * page.width + x) * 4) as usize;
            [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]]
        };
        // Signed signature's green left bar (x 48..53, y 256..312).
        let bar = px(50.0, 284.0);
        assert!(bar[1] > bar[0] + 40, "expected green signature bar, got {bar:?}");
        // The unsigned signature widget (amber dashed box, cream fill) must be gone.
        let inside_unsigned = px(300.0, 200.0);
        assert!(inside_unsigned.iter().all(|&c| c > 200), "{inside_unsigned:?}");
    }

    #[test]
    fn without_preserve_signed_drops_signed_visual() {
        let input = fixtures::make_form_pdf().unwrap();
        let mut opts = fast_opts();
        opts.preserve_signed_signatures = false;
        let (_, report) = nuke_pdf_bytes(&input, None, &opts).unwrap();
        assert_eq!(report.signed_signatures_preserved, 0);
    }

    #[test]
    fn rejects_invalid_dpi_and_garbage() {
        let input = fixtures::make_simple_pdf("x", 1).unwrap();
        let opts = NukeOptions { dpi: 0.0, ..Default::default() };
        assert!(nuke_pdf_bytes(&input, None, &opts).is_err());
        assert!(nuke_pdf_bytes(b"not a pdf", None, &fast_opts()).is_err());
    }

    #[test]
    fn nuke_file_and_document() {
        let dir = std::env::temp_dir().join(format!("nuke-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("form.pdf");
        std::fs::write(&input, fixtures::make_form_pdf().unwrap()).unwrap();
        let report = nuke_pdf_file(&input, &fast_opts()).unwrap();
        let out = report.output_path.clone().unwrap();
        assert_eq!(out, dir.join("form_nuked.pdf"));
        assert!(out.exists());

        let pdoc = PdfDocument::open(&input).unwrap();
        let (nuked, r2) = nuke_document(&pdoc, &fast_opts()).unwrap();
        assert_eq!(nuked.page_count(), 1);
        assert_eq!(r2.pages_nuked, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn nukes_xfa_and_portfolio_fixtures() {
        for bytes in [fixtures::make_xfa_pdf().unwrap(), fixtures::make_portfolio_pdf().unwrap()] {
            let (out, report) = nuke_pdf_bytes(&bytes, None, &fast_opts()).unwrap();
            assert_eq!(report.pages_nuked, 1);
            let s = String::from_utf8_lossy(&out);
            assert!(!s.contains("/XFA") && !s.contains("/Collection") && !s.contains("/EmbeddedFiles"));
        }
    }

    #[test]
    fn map_rect_handles_crop_and_rotation() {
        let g = PageGeom { crop: PdfRect::new(10.0, 20.0, 110.0, 220.0), rotation: 0 };
        let r = map_rect(&PdfRect::new(20.0, 30.0, 40.0, 50.0), &g);
        assert_eq!(r, PdfRect::new(10.0, 10.0, 30.0, 30.0));
        let g90 = PageGeom { crop: PdfRect::new(0.0, 0.0, 100.0, 200.0), rotation: 90 };
        // Bottom-left corner of an unrotated page lands at the top-left.
        let r = map_rect(&PdfRect::new(0.0, 0.0, 10.0, 10.0), &g90);
        assert_eq!(r, PdfRect::new(0.0, 90.0, 10.0, 100.0));
    }

    #[test]
    fn rotated_page_dimensions_are_swapped() {
        let mut src = make_doc_sized(&["R"], 200.0, 400.0);
        let pid = page_ids(&src)[0];
        src.get_dictionary_mut(pid).unwrap().set("Rotate", 90);
        let bytes = save(&mut src);
        let (out, _) = nuke_pdf_bytes(&bytes, None, &fast_opts()).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let info = &crate::pages::list_page_infos(&doc)[0];
        assert!((info.width_pt - 400.0).abs() < 0.01 && (info.height_pt - 200.0).abs() < 0.01);
        assert_eq!(info.rotation, 0);
    }
}
