//! PDF annotation extraction, creation, removal, and redaction burn-in.

use crate::pages::{
    as_dict_any, dict_get_array, dict_get_name, dict_get_text, fmt_num, helvetica_font_dict,
    literal, name, num, page_annots, page_id_at, page_ids, pdf_date_now, pdf_literal,
    push_to_array_entry, real_array, rect_obj, rect_of, resolve, set_page_annots,
    wrap_and_append_content, wrap_text_lines,
};
use crate::types::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use uuid::Uuid;

fn subtype_to_kind(subtype: &[u8]) -> Option<AnnotationKind> {
    match subtype {
        b"Widget" => None, // Pure form widgets are handled in forms.rs
        b"Highlight" => Some(AnnotationKind::Highlight),
        b"Underline" => Some(AnnotationKind::Underline),
        b"StrikeOut" => Some(AnnotationKind::StrikeOut),
        b"Text" => Some(AnnotationKind::TextNote),
        b"FreeText" => Some(AnnotationKind::FreeText),
        b"Ink" => Some(AnnotationKind::Ink),
        b"Square" => Some(AnnotationKind::Square),
        b"Circle" => Some(AnnotationKind::Circle),
        b"Line" => Some(AnnotationKind::Line),
        b"Stamp" => Some(AnnotationKind::Stamp),
        b"Redact" => Some(AnnotationKind::Redact),
        b"Link" => Some(AnnotationKind::Link),
        other => Some(AnnotationKind::Other(
            String::from_utf8_lossy(other).into_owned(),
        )),
    }
}

fn kind_to_subtype(kind: &AnnotationKind) -> &str {
    match kind {
        AnnotationKind::Highlight => "Highlight",
        AnnotationKind::Underline => "Underline",
        AnnotationKind::StrikeOut => "StrikeOut",
        AnnotationKind::TextNote => "Text",
        AnnotationKind::FreeText => "FreeText",
        AnnotationKind::Ink => "Ink",
        AnnotationKind::Square => "Square",
        AnnotationKind::Circle => "Circle",
        AnnotationKind::Line => "Line",
        AnnotationKind::Stamp => "Stamp",
        AnnotationKind::Redact => "Redact",
        AnnotationKind::Link => "Link",
        AnnotationKind::Other(s) => s.as_str(),
    }
}

fn parse_color(doc: &Document, dict: &Dictionary) -> [f32; 3] {
    let Some(arr) = dict_get_array(doc, dict, b"C") else {
        return [1.0, 0.92, 0.23]; // Default highlight yellow
    };
    let vals: Vec<f32> = arr.iter().filter_map(|o| num(doc, o)).collect();
    match vals.as_slice() {
        [g] => [*g, *g, *g],
        [r, g, b] => [*r, *g, *b],
        [c, m, y, k] => [
            (1.0 - c) * (1.0 - k),
            (1.0 - m) * (1.0 - k),
            (1.0 - y) * (1.0 - k),
        ],
        _ => [1.0, 0.92, 0.23],
    }
}

fn parse_ink_list(doc: &Document, dict: &Dictionary) -> Vec<Vec<(f32, f32)>> {
    let Some(list) = dict_get_array(doc, dict, b"InkList") else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for path_obj in list {
        if let Object::Array(coords) = resolve(doc, path_obj) {
            let nums: Vec<f32> = coords.iter().filter_map(|o| num(doc, o)).collect();
            let pts: Vec<(f32, f32)> = nums
                .chunks_exact(2)
                .map(|c| (c[0], c[1]))
                .collect();
            if !pts.is_empty() {
                paths.push(pts);
            }
        }
    }
    paths
}

fn fallback_annot_id(obj: &Object, idx: usize) -> String {
    match obj {
        Object::Reference((num, _)) => format!("annot-{num}-{idx}"),
        _ => format!("annot-inline-{idx}"),
    }
}

/// Extract annotations from a single page (if `Some(idx)`) or all pages (`None`).
/// Pure `/Widget` form fields are excluded.
pub fn extract_annotations(doc: &Document, page_index: Option<usize>) -> Vec<AnnotationInfo> {
    let pids = page_ids(doc);
    let targets: Vec<(usize, ObjectId)> = match page_index {
        Some(idx) => pids.get(idx).copied().map(|id| vec![(idx, id)]).unwrap_or_default(),
        None => pids.into_iter().enumerate().collect(),
    };

    let mut out = Vec::new();
    for (pidx, pid) in targets {
        for (i, entry) in page_annots(doc, pid).iter().enumerate() {
            let Some(dict) = as_dict_any(resolve(doc, entry)) else {
                continue;
            };
            let Some(subtype) = dict_get_name(doc, dict, b"Subtype") else {
                continue;
            };
            // Popup windows are UI chrome for another annotation, not annotations themselves.
            if subtype.as_slice() == b"Popup" {
                continue;
            }
            let Some(kind) = subtype_to_kind(&subtype) else {
                continue;
            };
            let id = dict_get_text(doc, dict, b"NM")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| fallback_annot_id(entry, i));
            let rect = dict
                .get(b"Rect")
                .ok()
                .and_then(|o| rect_of(doc, o))
                .unwrap_or(PdfRect::new(0.0, 0.0, 0.0, 0.0));
            let contents = dict_get_text(doc, dict, b"Contents");
            let author = dict_get_text(doc, dict, b"T");
            let color = parse_color(doc, dict);
            let opacity = dict
                .get(b"CA")
                .ok()
                .and_then(|o| num(doc, o))
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let ink_paths = parse_ink_list(doc, dict);

            out.push(AnnotationInfo {
                id,
                page_index: pidx,
                kind,
                rect,
                contents,
                author,
                color,
                opacity,
                ink_paths,
            });
        }
    }
    out
}

fn build_annot_appearance(
    doc: &mut Document,
    annot: &AnnotationInfo,
    quads: Option<&[[f32; 8]]>,
) -> Option<ObjectId> {
    let r = annot.rect;
    let w = r.width().max(1.0);
    let h = r.height().max(1.0);
    let [cr, cg, cb] = annot.color.map(|c| c.clamp(0.0, 1.0));
    let opacity = annot.opacity.clamp(0.0, 1.0);

    let mut gs = Dictionary::new();
    gs.set("Type", name("ExtGState"));
    gs.set("ca", opacity);
    gs.set("CA", opacity);
    if annot.kind == AnnotationKind::Highlight {
        gs.set("BM", name("Multiply"));
    }
    let gs_id = doc.add_object(Object::Dictionary(gs));

    let mut needs_font = false;
    let body = match annot.kind {
        AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut
            if quads.is_some_and(|q| !q.is_empty()) =>
        {
            markup_quads_body(&annot.kind, quads.unwrap_or(&[]), r, [cr, cg, cb])
        }
        AnnotationKind::Highlight => {
            format!(
                "q\n/GS0 gs\n{} {} {} rg\n0 0 {} {} re f\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(w),
                fmt_num(h),
            )
        }
        AnnotationKind::Underline => {
            format!(
                "q\n/GS0 gs\n{} {} {} RG 1.2 w\n0 1 m {} 1 l S\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(w),
            )
        }
        AnnotationKind::StrikeOut => {
            let mid = h * 0.5;
            format!(
                "q\n/GS0 gs\n{} {} {} RG 1.2 w\n0 {} m {} {} l S\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(mid),
                fmt_num(w),
                fmt_num(mid),
            )
        }
        AnnotationKind::Square => {
            format!(
                "q\n/GS0 gs\n{} {} {} RG 1.5 w\n0.75 0.75 {} {} re S\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num((w - 1.5).max(0.5)),
                fmt_num((h - 1.5).max(0.5)),
            )
        }
        AnnotationKind::Circle => {
            // 4-segment cubic Bezier approximation of an ellipse inside [0..w, 0..h]
            let rx = (w - 1.5).max(0.5) / 2.0;
            let ry = (h - 1.5).max(0.5) / 2.0;
            let cx = w / 2.0;
            let cy = h / 2.0;
            let k = 0.5522848_f32;
            let kx = rx * k;
            let ky = ry * k;
            format!(
                "q\n/GS0 gs\n{} {} {} RG 1.5 w\n\
                {} {} m\n\
                {} {} {} {} {} {} c\n\
                {} {} {} {} {} {} c\n\
                {} {} {} {} {} {} c\n\
                {} {} {} {} {} {} c\n\
                S\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(cx + rx),
                fmt_num(cy),
                fmt_num(cx + rx),
                fmt_num(cy + ky),
                fmt_num(cx + kx),
                fmt_num(cy + ry),
                fmt_num(cx),
                fmt_num(cy + ry),
                fmt_num(cx - kx),
                fmt_num(cy + ry),
                fmt_num(cx - rx),
                fmt_num(cy + ky),
                fmt_num(cx - rx),
                fmt_num(cy),
                fmt_num(cx - rx),
                fmt_num(cy - ky),
                fmt_num(cx - kx),
                fmt_num(cy - ry),
                fmt_num(cx),
                fmt_num(cy - ry),
                fmt_num(cx + kx),
                fmt_num(cy - ry),
                fmt_num(cx + rx),
                fmt_num(cy - ky),
                fmt_num(cx + rx),
                fmt_num(cy),
            )
        }
        AnnotationKind::Line => {
            format!(
                "q\n/GS0 gs\n{} {} {} RG 1.5 w\n0 0 m {} {} l S\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(w),
                fmt_num(h),
            )
        }
        AnnotationKind::Ink => {
            let mut s = format!(
                "q\n/GS0 gs\n{} {} {} RG 1.5 w 1 J 1 j\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
            );
            for path in &annot.ink_paths {
                if let Some(&(x0, y0)) = path.first() {
                    s.push_str(&format!("{} {} m\n", fmt_num(x0 - r.x1), fmt_num(y0 - r.y1)));
                    for &(x, y) in &path[1..] {
                        s.push_str(&format!("{} {} l\n", fmt_num(x - r.x1), fmt_num(y - r.y1)));
                    }
                    s.push_str("S\n");
                }
            }
            s.push_str("Q\n");
            s
        }
        AnnotationKind::FreeText => {
            needs_font = true;
            let text = annot.contents.as_deref().unwrap_or("");
            let font_size = 11.0_f32;
            let lines = wrap_text_lines(text, font_size, (w - 6.0).max(10.0));
            let mut s = format!(
                "q\n/GS0 gs\n1 1 0.92 rg\n0 0 {} {} re f\n{} {} {} RG 0.75 w\n0.375 0.375 {} {} re S\nBT\n/Helv {} Tf\n0 g\n",
                fmt_num(w),
                fmt_num(h),
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num((w - 0.75).max(0.5)),
                fmt_num((h - 0.75).max(0.5)),
                fmt_num(font_size),
            );
            let mut y = h - 3.0 - font_size;
            for line in lines {
                s.push_str(&format!(
                    "1 0 0 1 3 {} Tm\n{} Tj\n",
                    fmt_num(y),
                    pdf_literal(&line)
                ));
                y -= font_size * 1.2;
            }
            s.push_str("ET\nQ\n");
            s
        }
        AnnotationKind::TextNote => {
            format!(
                "q\n/GS0 gs\n{} {} {} rg\n0 0 {} {} re f\n0.3 0.3 0.3 RG 0.75 w\n0.375 0.375 {} {} re S\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(w),
                fmt_num(h),
                fmt_num((w - 0.75).max(0.5)),
                fmt_num((h - 0.75).max(0.5)),
            )
        }
        AnnotationKind::Stamp => {
            needs_font = true;
            let label = annot.contents.as_deref().unwrap_or("APPROVED");
            let font_size = (h * 0.45).clamp(8.0, 24.0);
            format!(
                "q\n/GS0 gs\n{} {} {} RG 2 w\n1 1 {} {} re S\nBT\n/Helv {} Tf\n{} {} {} rg\n1 0 0 1 6 {} Tm\n{} Tj\nET\nQ\n",
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num((w - 2.0).max(0.5)),
                fmt_num((h - 2.0).max(0.5)),
                fmt_num(font_size),
                fmt_num(cr),
                fmt_num(cg),
                fmt_num(cb),
                fmt_num(((h - font_size * 0.72) / 2.0).max(2.0)),
                pdf_literal(label),
            )
        }
        AnnotationKind::Redact => {
            // Redact preview: red outline with translucent dark fill
            format!(
                "q\n0.85 0.1 0.1 RG 1.2 w\n0.6 0.6 {} {} re S\n/GS0 gs\n0 0 0 rg\n0.6 0.6 {} {} re f\nQ\n",
                fmt_num((w - 1.2).max(0.5)),
                fmt_num((h - 1.2).max(0.5)),
                fmt_num((w - 1.2).max(0.5)),
                fmt_num((h - 1.2).max(0.5)),
            )
        }
        AnnotationKind::Link | AnnotationKind::Other(_) => return None,
    };

    let mut ext_gs = Dictionary::new();
    ext_gs.set("GS0", Object::Reference(gs_id));
    let mut resources = Dictionary::new();
    resources.set("ExtGState", Object::Dictionary(ext_gs));
    if needs_font {
        let helv_id = doc.add_object(Object::Dictionary(helvetica_font_dict()));
        let mut fonts = Dictionary::new();
        fonts.set("Helv", Object::Reference(helv_id));
        resources.set("Font", Object::Dictionary(fonts));
    }

    let mut form_dict = Dictionary::new();
    form_dict.set("Type", name("XObject"));
    form_dict.set("Subtype", name("Form"));
    form_dict.set("FormType", 1);
    form_dict.set("BBox", real_array(&[0.0, 0.0, w, h]));
    form_dict.set("Resources", Object::Dictionary(resources));

    Some(doc.add_object(Object::Stream(Stream::new(form_dict, body.into_bytes()))))
}

/// Appearance-stream body for text markup drawn over `quads`, relative to `rect`'s origin.
fn markup_quads_body(kind: &AnnotationKind, quads: &[[f32; 8]], rect: PdfRect, color: [f32; 3]) -> String {
    let mut s = String::from("q\n/GS0 gs\n");
    let (ox, oy) = (rect.x1, rect.y1);
    let p = |x: f32, y: f32| format!("{} {}", fmt_num(x - ox), fmt_num(y - oy));
    let [cr, cg, cb] = color;
    match kind {
        AnnotationKind::Highlight => {
            s.push_str(&format!("{} {} {} rg\n", fmt_num(cr), fmt_num(cg), fmt_num(cb)));
            for q in quads {
                // TL, TR, BR, BL
                s.push_str(&format!(
                    "{} m {} l {} l {} l h f\n",
                    p(q[0], q[1]),
                    p(q[2], q[3]),
                    p(q[6], q[7]),
                    p(q[4], q[5])
                ));
            }
        }
        _ => {
            s.push_str(&format!("{} {} {} RG 1 w\n", fmt_num(cr), fmt_num(cg), fmt_num(cb)));
            for q in quads {
                let (tl, tr, bl, br) = ((q[0], q[1]), (q[2], q[3]), (q[4], q[5]), (q[6], q[7]));
                let (a, b) = if *kind == AnnotationKind::Underline {
                    // Just above the bottom edge, along the cell's up direction.
                    let (vx, vy) = (tl.0 - bl.0, tl.1 - bl.1);
                    let l = vx.hypot(vy).max(1e-3);
                    let off = (1.2_f32).min(l * 0.25) / l;
                    ((bl.0 + vx * off, bl.1 + vy * off), (br.0 + vx * off, br.1 + vy * off))
                } else {
                    (((tl.0 + bl.0) / 2.0, (tl.1 + bl.1) / 2.0), ((tr.0 + br.0) / 2.0, (tr.1 + br.1) / 2.0))
                };
                s.push_str(&format!("{} m {} l S\n", p(a.0, a.1), p(b.0, b.1)));
            }
        }
    }
    s.push_str("Q\n");
    s
}

fn annotation_quads_of(doc: &Document, oid: ObjectId) -> Vec<[f32; 8]> {
    let Ok(dict) = doc.get_dictionary(oid) else { return Vec::new() };
    let Some(arr) = dict_get_array(doc, dict, b"QuadPoints") else { return Vec::new() };
    let v: Vec<f32> = arr.iter().filter_map(|o| num(doc, o)).collect();
    v.chunks(8).filter(|c| c.len() == 8).map(|c| [c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]).collect()
}

/// `/QuadPoints` of the annotation with id `annot_id` (one `[TLx,TLy,TRx,TRy,BLx,BLy,BRx,BRy]` per quad).
pub fn annotation_quads(doc: &Document, page_index: usize, annot_id: &str) -> Vec<[f32; 8]> {
    let Ok(page_id) = page_id_at(doc, page_index) else { return Vec::new() };
    for (i, entry) in page_annots(doc, page_id).iter().enumerate() {
        let Object::Reference(oid) = entry else { continue };
        let Some(d) = as_dict_any(resolve(doc, entry)) else { continue };
        let id = dict_get_text(doc, d, b"NM").filter(|s| !s.is_empty()).unwrap_or_else(|| fallback_annot_id(entry, i));
        if id == annot_id {
            return annotation_quads_of(doc, *oid);
        }
    }
    Vec::new()
}

/// Add an annotation to the specified page of the document.
pub fn add_annotation(doc: &mut Document, annot: &AnnotationInfo) -> PdfResult<()> {
    add_annotation_inner(doc, annot, None)
}

/// Add a Highlight / Underline / StrikeOut covering `quads` (`/QuadPoints` order: TL, TR, BL, BR
/// per quad, typically one per text line). `/Rect` becomes the bounds of the quads and the
/// appearance stream paints exactly the quads.
pub fn add_markup_annotation(doc: &mut Document, annot: &AnnotationInfo, quads: &[[f32; 8]]) -> PdfResult<()> {
    add_annotation_inner(doc, annot, Some(quads))
}

fn add_annotation_inner(doc: &mut Document, annot: &AnnotationInfo, quads: Option<&[[f32; 8]]>) -> PdfResult<()> {
    let page_id = page_id_at(doc, annot.page_index)?;
    let quads = quads.filter(|q| !q.is_empty());
    let mut annot = annot.clone();
    if let Some(q) = quads {
        let b = q.iter().map(crate::textsel::quad_bounds).reduce(|a, b| crate::text::union(&a, &b));
        if let Some(b) = b {
            annot.rect = b;
        }
    }
    let annot = &annot;
    let r = annot.rect;

    let nm = if annot.id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        annot.id.clone()
    };

    let mut dict = Dictionary::new();
    dict.set("Type", name("Annot"));
    dict.set("Subtype", name(kind_to_subtype(&annot.kind)));
    dict.set("Rect", rect_obj(&r));
    dict.set("C", real_array(&annot.color.map(|c| c.clamp(0.0, 1.0))));
    dict.set("CA", annot.opacity.clamp(0.0, 1.0));
    dict.set("NM", literal(&nm));
    dict.set("M", literal(&pdf_date_now()));
    dict.set("F", 4); // Print flag
    dict.set("P", Object::Reference(page_id));

    if let Some(contents) = &annot.contents {
        dict.set("Contents", literal(contents));
    }
    if let Some(author) = &annot.author {
        dict.set("T", literal(author));
    }

    match annot.kind {
        AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut => {
            // QuadPoints: top-left, top-right, bottom-left, bottom-right
            match quads {
                Some(qs) => {
                    let flat: Vec<f32> = qs.iter().flatten().copied().collect();
                    dict.set("QuadPoints", real_array(&flat));
                }
                None => dict.set(
                    "QuadPoints",
                    real_array(&[r.x1, r.y2, r.x2, r.y2, r.x1, r.y1, r.x2, r.y1]),
                ),
            }
        }
        AnnotationKind::Ink => {
            let paths: Vec<Object> = annot
                .ink_paths
                .iter()
                .map(|path| {
                    let mut coords = Vec::with_capacity(path.len() * 2);
                    for &(x, y) in path {
                        coords.push(Object::from(x));
                        coords.push(Object::from(y));
                    }
                    Object::Array(coords)
                })
                .collect();
            dict.set("InkList", Object::Array(paths));
        }
        AnnotationKind::FreeText => {
            dict.set("DA", literal("/Helv 11 Tf 0 g"));
        }
        AnnotationKind::Line => {
            dict.set("L", real_array(&[r.x1, r.y1, r.x2, r.y2]));
        }
        AnnotationKind::Redact => {
            dict.set("IC", real_array(&[0.0, 0.0, 0.0])); // Interior fill color: opaque black
        }
        _ => {}
    }

    if let Some(ap_id) = build_annot_appearance(doc, annot, quads) {
        let mut ap = Dictionary::new();
        ap.set("N", Object::Reference(ap_id));
        dict.set("AP", Object::Dictionary(ap));
    }

    let annot_id = doc.add_object(Object::Dictionary(dict));
    push_to_array_entry(doc, page_id, b"Annots", Object::Reference(annot_id))?;
    Ok(())
}

/// Where a link annotation points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// Zero-based page index.
    Page(usize),
    Uri(String),
}

/// Resolve the destination of a link annotation (explicit `/Dest` array, `/A` GoTo with
/// an explicit destination, or `/A` URI action).
pub fn link_target(doc: &Document, page_index: usize, annot_id: &str) -> Option<LinkTarget> {
    let page_id = page_id_at(doc, page_index).ok()?;
    let pages = crate::pages::page_index_map(doc);
    let page_of = |arr: &[Object]| -> Option<LinkTarget> {
        let r = arr.first()?.as_reference().ok()?;
        pages.get(&r).copied().map(LinkTarget::Page)
    };
    for (i, entry) in page_annots(doc, page_id).iter().enumerate() {
        let Some(dict) = as_dict_any(resolve(doc, entry)) else { continue };
        let id = dict_get_text(doc, dict, b"NM")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback_annot_id(entry, i));
        if id != annot_id {
            continue;
        }
        if let Some(arr) = dict_get_array(doc, dict, b"Dest") {
            return page_of(arr);
        }
        let action = crate::pages::dict_get_dict(doc, dict, b"A")?;
        return match dict_get_name(doc, action, b"S")?.as_slice() {
            b"GoTo" => page_of(dict_get_array(doc, action, b"D")?),
            b"URI" => dict_get_text(doc, action, b"URI").map(LinkTarget::Uri),
            _ => None,
        };
    }
    None
}

/// Replace the `/Contents` of an annotation (found by id on `page_index`). Free-text
/// annotations get a rebuilt appearance stream so the new text renders. Returns
/// `Ok(false)` when the annotation does not exist.
pub fn set_annotation_contents(
    doc: &mut Document,
    page_index: usize,
    annot_id: &str,
    contents: &str,
) -> PdfResult<bool> {
    let page_id = page_id_at(doc, page_index)?;
    let Some(info) = extract_annotations(doc, Some(page_index)).into_iter().find(|a| a.id == annot_id) else {
        return Ok(false);
    };
    let mut target: Option<ObjectId> = None;
    for (i, entry) in page_annots(doc, page_id).iter().enumerate() {
        let id = as_dict_any(resolve(doc, entry)).map(|d| {
            dict_get_text(doc, d, b"NM")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| fallback_annot_id(entry, i))
        });
        if id.as_deref() == Some(annot_id) {
            target = entry.as_reference().ok();
            break;
        }
    }
    let Some(obj_id) = target else { return Ok(false) };
    let mut updated = info;
    updated.contents = Some(contents.to_string());
    let new_ap = if updated.kind == AnnotationKind::FreeText { build_annot_appearance(doc, &updated, None) } else { None };
    let dict = doc.get_dictionary_mut(obj_id)?;
    dict.set("Contents", literal(contents));
    dict.set("M", literal(&pdf_date_now()));
    if let Some(ap_id) = new_ap {
        let mut ap = Dictionary::new();
        ap.set("N", Object::Reference(ap_id));
        dict.set("AP", Object::Dictionary(ap));
    }
    Ok(true)
}

/// Remove an annotation by its `/NM` id (or fallback synthetic id) on `page_index`.
/// Returns `Ok(true)` if an annotation was removed.
pub fn remove_annotation(doc: &mut Document, page_index: usize, annot_id: &str) -> PdfResult<bool> {
    let page_id = page_id_at(doc, page_index)?;
    let entries = page_annots(doc, page_id);
    if entries.is_empty() {
        return Ok(false);
    }

    let mut kept = Vec::with_capacity(entries.len());
    let mut removed_ids = Vec::new();
    let mut found = false;

    for (i, entry) in entries.into_iter().enumerate() {
        let matches = as_dict_any(resolve(doc, &entry))
            .map(|d| {
                let id = dict_get_text(doc, d, b"NM")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| fallback_annot_id(&entry, i));
                id == annot_id
            })
            .unwrap_or(false);
        if matches {
            found = true;
            if let Object::Reference(id) = entry {
                removed_ids.push(id);
            }
        } else {
            kept.push(entry);
        }
    }

    if found {
        set_page_annots(doc, page_id, kept)?;
        for id in removed_ids {
            doc.objects.remove(&id);
        }
    }
    Ok(found)
}

/// Burn in all `Redact` annotations across the document as solid opaque black
/// rectangles in the page content streams and remove the redact annotation
/// dictionaries. Returns the total number of redactions applied.
pub fn apply_redactions(doc: &mut Document) -> PdfResult<usize> {
    let pids = page_ids(doc);
    let mut total = 0usize;

    for pid in pids {
        let entries = page_annots(doc, pid);
        if entries.is_empty() {
            continue;
        }
        let mut kept = Vec::with_capacity(entries.len());
        let mut redact_rects: Vec<PdfRect> = Vec::new();
        let mut removed_ids: Vec<ObjectId> = Vec::new();

        for entry in entries {
            let is_redact = as_dict_any(resolve(doc, &entry))
                .and_then(|d| dict_get_name(doc, d, b"Subtype"))
                .as_deref()
                == Some(b"Redact");
            if is_redact {
                if let Some(rect) = as_dict_any(resolve(doc, &entry))
                    .and_then(|d| d.get(b"Rect").ok())
                    .and_then(|o| rect_of(doc, o))
                {
                    redact_rects.push(rect);
                }
                if let Object::Reference(id) = entry {
                    removed_ids.push(id);
                }
                total += 1;
            } else {
                kept.push(entry);
            }
        }

        if !redact_rects.is_empty() {
            let mut stream = String::from("q\n0 0 0 rg\n");
            for r in &redact_rects {
                stream.push_str(&format!(
                    "{} {} {} {} re f\n",
                    fmt_num(r.x1),
                    fmt_num(r.y1),
                    fmt_num(r.width()),
                    fmt_num(r.height()),
                ));
            }
            stream.push_str("Q\n");
            wrap_and_append_content(doc, pid, stream.into_bytes())?;
        }

        if !removed_ids.is_empty() || kept.len() < page_annots(doc, pid).len() {
            set_page_annots(doc, pid, kept)?;
            for id in removed_ids {
                doc.objects.remove(&id);
            }
        }
    }

    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::test_util::*;

    fn make_annot(id: &str, page_index: usize, kind: AnnotationKind, rect: PdfRect) -> AnnotationInfo {
        AnnotationInfo {
            id: id.into(),
            page_index,
            kind,
            rect,
            contents: Some("Sample note".into()),
            author: Some("Tester".into()),
            color: [1.0, 0.9, 0.0],
            opacity: 0.5,
            ink_paths: vec![],
        }
    }

    #[test]
    fn add_extract_and_remove_annotations() {
        let mut doc = make_doc(&["Page 1", "Page 2"]);

        let hl = make_annot("hl-1", 0, AnnotationKind::Highlight, PdfRect::new(72.0, 710.0, 180.0, 730.0));
        add_annotation(&mut doc, &hl).unwrap();

        let mut ink = make_annot("ink-1", 0, AnnotationKind::Ink, PdfRect::new(100.0, 400.0, 200.0, 500.0));
        ink.ink_paths = vec![vec![(105.0, 410.0), (150.0, 450.0), (195.0, 490.0)]];
        add_annotation(&mut doc, &ink).unwrap();

        let ft = make_annot("ft-1", 1, AnnotationKind::FreeText, PdfRect::new(50.0, 500.0, 250.0, 560.0));
        add_annotation(&mut doc, &ft).unwrap();

        // Also add a form widget on page 0 and ensure extract_annotations skips it.
        let field = FormFieldInfo {
            name: "F1".into(),
            kind: FormFieldKind::Text,
            page_index: 0,
            rect: PdfRect::new(10.0, 10.0, 100.0, 30.0),
            value: None,
            default_value: None,
            options: vec![],
            export_value: None,
            is_checked: false,
            is_readonly: false,
            is_required: false,
            is_multiline: false,
            is_signed: false,
            flags: 0,
            tooltip: None,
            default_appearance: None,
            alignment: None,
        };
        crate::forms::add_form_field(&mut doc, &field).unwrap();

        let mut doc = roundtrip(&mut doc);
        let all = extract_annotations(&doc, None);
        assert_eq!(all.len(), 3);
        assert_eq!(extract_annotations(&doc, Some(0)).len(), 2);
        assert_eq!(extract_annotations(&doc, Some(1)).len(), 1);
        assert_eq!(all[0].id, "hl-1");
        assert_eq!(all[0].kind, AnnotationKind::Highlight);
        assert_eq!(all[1].ink_paths.len(), 1);
        assert_eq!(all[1].ink_paths[0].len(), 3);

        assert!(remove_annotation(&mut doc, 0, "hl-1").unwrap());
        assert!(!remove_annotation(&mut doc, 0, "hl-1").unwrap());
        let doc = roundtrip(&mut doc);
        assert_eq!(extract_annotations(&doc, Some(0)).len(), 1);
    }

    #[test]
    fn apply_redactions_burns_black_rect_and_removes_annots() {
        let mut doc = make_doc_sized(&["Top Secret"], 200.0, 100.0);
        let red = make_annot("red-1", 0, AnnotationKind::Redact, PdfRect::new(20.0, 20.0, 120.0, 60.0));
        add_annotation(&mut doc, &red).unwrap();
        let note = make_annot("note-1", 0, AnnotationKind::TextNote, PdfRect::new(150.0, 70.0, 170.0, 90.0));
        add_annotation(&mut doc, &note).unwrap();

        let count = apply_redactions(&mut doc).unwrap();
        assert_eq!(count, 1);

        let bytes = save(&mut doc);
        let reloaded = Document::load_mem(&bytes).unwrap();
        let remaining = extract_annotations(&reloaded, None);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "note-1");

        // Render and verify the redacted region is solid black!
        let rendered = crate::render::render_page_from_bytes(&bytes, 0, 1.0).unwrap();
        // PDF y in [20, 60] on a 100pt tall page => image y in [40, 80]; center is (70, 60)
        let idx = ((60 * rendered.width + 70) * 4) as usize;
        assert_eq!(&rendered.rgba[idx..idx + 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn set_contents_rebuilds_free_text_and_ignores_popup() {
        let mut doc = make_doc(&["Page 1"]);
        let ft = make_annot("ft-9", 0, AnnotationKind::FreeText, PdfRect::new(50.0, 500.0, 250.0, 560.0));
        add_annotation(&mut doc, &ft).unwrap();
        assert!(set_annotation_contents(&mut doc, 0, "ft-9", "Changed text").unwrap());
        assert!(!set_annotation_contents(&mut doc, 0, "missing", "x").unwrap());
        let got = extract_annotations(&doc, Some(0));
        assert_eq!(got[0].contents.as_deref(), Some("Changed text"));
        // A Popup annotation is not reported.
        let pid = page_id_at(&doc, 0).unwrap();
        let mut popup = Dictionary::new();
        popup.set("Type", name("Annot"));
        popup.set("Subtype", name("Popup"));
        popup.set("Rect", real_array(&[0.0, 0.0, 10.0, 10.0]));
        let popup_id = doc.add_object(Object::Dictionary(popup));
        push_to_array_entry(&mut doc, pid, b"Annots", Object::Reference(popup_id)).unwrap();
        assert_eq!(extract_annotations(&doc, Some(0)).len(), 1);
    }

    #[test]
    fn link_targets_resolve() {
        let mut doc = make_doc(&["A", "B"]);
        let p0 = page_id_at(&doc, 0).unwrap();
        let p1 = page_id_at(&doc, 1).unwrap();
        let mut goto = Dictionary::new();
        goto.set("Type", name("Annot"));
        goto.set("Subtype", name("Link"));
        goto.set("NM", literal("l1"));
        goto.set("Rect", real_array(&[0.0, 0.0, 10.0, 10.0]));
        goto.set("Dest", Object::Array(vec![Object::Reference(p1), name("Fit")]));
        let g = doc.add_object(Object::Dictionary(goto));
        let mut action = Dictionary::new();
        action.set("S", name("URI"));
        action.set("URI", literal("https://example.com"));
        let mut uri = Dictionary::new();
        uri.set("Type", name("Annot"));
        uri.set("Subtype", name("Link"));
        uri.set("NM", literal("l2"));
        uri.set("Rect", real_array(&[0.0, 20.0, 10.0, 30.0]));
        uri.set("A", Object::Dictionary(action));
        let u = doc.add_object(Object::Dictionary(uri));
        push_to_array_entry(&mut doc, p0, b"Annots", Object::Reference(g)).unwrap();
        push_to_array_entry(&mut doc, p0, b"Annots", Object::Reference(u)).unwrap();
        assert_eq!(link_target(&doc, 0, "l1"), Some(LinkTarget::Page(1)));
        assert_eq!(link_target(&doc, 0, "l2"), Some(LinkTarget::Uri("https://example.com".into())));
        assert_eq!(link_target(&doc, 0, "nope"), None);
    }
}

// ---------------------------------------------------------------------------
// Style editing (inspector: color / opacity)
// ---------------------------------------------------------------------------

/// Change the color (`/C`) and opacity (`/CA`) of an annotation and regenerate its
/// appearance stream. Returns `Ok(false)` if the annotation was not found.
pub fn update_annotation_style(
    doc: &mut Document,
    page_index: usize,
    annot_id: &str,
    color: [f32; 3],
    opacity: f32,
) -> PdfResult<bool> {
    let page_id = page_id_at(doc, page_index)?;
    let entries = page_annots(doc, page_id);
    let mut target: Option<ObjectId> = None;
    for (i, entry) in entries.iter().enumerate() {
        let Object::Reference(oid) = entry else { continue };
        let matches = as_dict_any(resolve(doc, entry))
            .map(|d| {
                dict_get_text(doc, d, b"NM")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| fallback_annot_id(entry, i))
                    == annot_id
            })
            .unwrap_or(false);
        if matches {
            target = Some(*oid);
            break;
        }
    }
    let Some(oid) = target else { return Ok(false) };

    let color = color.map(|c| c.clamp(0.0, 1.0));
    let opacity = opacity.clamp(0.0, 1.0);
    let info = extract_annotations(doc, Some(page_index)).into_iter().find(|a| a.id == annot_id);
    let quads = annotation_quads_of(doc, oid);
    let new_ap = info.and_then(|mut info| {
        info.color = color;
        info.opacity = opacity;
        build_annot_appearance(doc, &info, Some(&quads))
    });

    let dict = doc.get_dictionary_mut(oid)?;
    dict.set("C", real_array(&color));
    dict.set("CA", opacity);
    dict.set("M", literal(&pdf_date_now()));
    if let Some(ap_id) = new_ap {
        let mut ap = Dictionary::new();
        ap.set("N", Object::Reference(ap_id));
        dict.set("AP", Object::Dictionary(ap));
    }
    Ok(true)
}
