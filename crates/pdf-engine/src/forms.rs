//! Interactive AcroForm inspection, filling, and creation.

use crate::pages::{
    as_dict_any, as_dict_any_mut, dict_get, dict_get_array, dict_get_dict, dict_get_i64,
    dict_get_name, dict_get_text, fmt_num, helvetica_font_dict, helvetica_text_width, literal,
    name, obj_text, page_annot_ids, page_id_at, page_ids, page_index_map, pdf_literal,
    push_to_array_entry, real_array, rect_obj, rect_of, resolve, wrap_text_lines, zapf_font_dict,
    MAX_DEPTH,
};
use crate::types::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{HashMap, HashSet};

const FF_READ_ONLY: u32 = 1 << 0;
const FF_REQUIRED: u32 = 1 << 1;
const FF_MULTILINE: u32 = 1 << 12;
const FF_RADIO: u32 = 1 << 15;
const FF_PUSHBUTTON: u32 = 1 << 16;
const FF_COMBO: u32 = 1 << 17;
const FF_MULTI_SELECT: u32 = 1 << 21;

#[derive(Clone, Default)]
struct Inherited {
    ft: Option<Vec<u8>>,
    ff: u32,
    v: Option<Object>,
    dv: Option<Object>,
    opt: Option<Vec<String>>,
    da: Option<String>,
    q: Option<i64>,
    tu: Option<String>,
}

fn parse_opt(doc: &Document, dict: &Dictionary) -> Option<Vec<String>> {
    let arr = dict_get_array(doc, dict, b"Opt")?;
    let mut opts = Vec::with_capacity(arr.len());
    for item in arr {
        match resolve(doc, item) {
            Object::Array(pair) => {
                // [export_val, display_val] - prefer display_val if present
                let chosen = pair.get(1).or_else(|| pair.first());
                if let Some(s) = chosen.and_then(|o| obj_text(doc, o)) {
                    opts.push(s);
                }
            }
            other => {
                if let Some(s) = obj_text(doc, other) {
                    opts.push(s);
                }
            }
        }
    }
    Some(opts)
}

fn classify_kind(ft: Option<&[u8]>, flags: u32) -> FormFieldKind {
    match ft {
        Some(b"Tx") => FormFieldKind::Text,
        Some(b"Btn") => {
            if (flags & FF_PUSHBUTTON) != 0 {
                FormFieldKind::Button
            } else if (flags & FF_RADIO) != 0 {
                FormFieldKind::Radio
            } else {
                FormFieldKind::Checkbox
            }
        }
        Some(b"Ch") => {
            if (flags & FF_COMBO) != 0 {
                FormFieldKind::Dropdown
            } else {
                FormFieldKind::ListBox
            }
        }
        Some(b"Sig") => FormFieldKind::Signature,
        Some(other) => FormFieldKind::Unknown(String::from_utf8_lossy(other).into_owned()),
        None => FormFieldKind::Unknown(String::new()),
    }
}

fn export_value_of(doc: &Document, dict: &Dictionary) -> Option<String> {
    let ap = dict_get_dict(doc, dict, b"AP")?;
    let n = dict_get_dict(doc, ap, b"N")?;
    for (k, _) in n.iter() {
        if k.as_slice() != b"Off" {
            return Some(String::from_utf8_lossy(k).into_owned());
        }
    }
    None
}

fn build_annot_page_map(doc: &Document) -> HashMap<ObjectId, usize> {
    let mut map = HashMap::new();
    for (idx, pid) in page_ids(doc).into_iter().enumerate() {
        for aid in page_annot_ids(doc, pid) {
            map.insert(aid, idx);
        }
    }
    map
}

fn widget_page_index(
    widget_id: Option<ObjectId>,
    dict: &Dictionary,
    annot_pages: &HashMap<ObjectId, usize>,
    page_map: &HashMap<ObjectId, usize>,
) -> usize {
    if let Some(id) = widget_id {
        if let Some(&idx) = annot_pages.get(&id) {
            return idx;
        }
    }
    if let Ok(p_ref) = dict.get(b"P").and_then(Object::as_reference) {
        if let Some(&idx) = page_map.get(&p_ref) {
            return idx;
        }
    }
    0
}

fn merge_inherited(doc: &Document, dict: &Dictionary, parent: &Inherited) -> Inherited {
    Inherited {
        ft: dict_get_name(doc, dict, b"FT").or_else(|| parent.ft.clone()),
        ff: dict_get_i64(doc, dict, b"Ff")
            .map(|v| v as u32)
            .unwrap_or(parent.ff),
        v: dict_get(doc, dict, b"V").cloned().or_else(|| parent.v.clone()),
        dv: dict_get(doc, dict, b"DV").cloned().or_else(|| parent.dv.clone()),
        opt: parse_opt(doc, dict).or_else(|| parent.opt.clone()),
        da: dict_get_text(doc, dict, b"DA").or_else(|| parent.da.clone()),
        q: dict_get_i64(doc, dict, b"Q").or(parent.q),
        tu: dict_get_text(doc, dict, b"TU").or_else(|| parent.tu.clone()),
    }
}

fn build_field_info(
    doc: &Document,
    widget_id: Option<ObjectId>,
    dict: &Dictionary,
    full_name: String,
    inh: &Inherited,
    annot_pages: &HashMap<ObjectId, usize>,
    page_map: &HashMap<ObjectId, usize>,
) -> FormFieldInfo {
    let kind = classify_kind(inh.ft.as_deref(), inh.ff);
    let page_index = widget_page_index(widget_id, dict, annot_pages, page_map);
    let rect = dict
        .get(b"Rect")
        .ok()
        .and_then(|o| rect_of(doc, o))
        .unwrap_or(PdfRect::new(0.0, 0.0, 0.0, 0.0));

    let is_signed = if kind == FormFieldKind::Signature {
        inh.v
            .as_ref()
            .and_then(|v| as_dict_any(resolve(doc, v)))
            .map(|vd| vd.has(b"Contents") || vd.has(b"ByteRange"))
            .unwrap_or(false)
    } else {
        false
    };

    let export_value = if matches!(kind, FormFieldKind::Checkbox | FormFieldKind::Radio) {
        export_value_of(doc, dict).or_else(|| Some("Yes".to_string()))
    } else {
        None
    };

    let value = if kind == FormFieldKind::Signature {
        inh.v
            .as_ref()
            .and_then(|v| as_dict_any(resolve(doc, v)))
            .and_then(|vd| dict_get_text(doc, vd, b"Name"))
    } else {
        inh.v.as_ref().and_then(|v| match resolve(doc, v) {
            // Multi-select list boxes store /V as an array: joined with newlines.
            Object::Array(items) => {
                Some(items.iter().filter_map(|o| obj_text(doc, o)).collect::<Vec<_>>().join("\n"))
            }
            _ => obj_text(doc, v),
        })
    };

    let default_value = inh.dv.as_ref().and_then(|v| obj_text(doc, v));

    let as_state = dict_get_name(doc, dict, b"AS")
        .map(|n| String::from_utf8_lossy(&n).into_owned());
    let is_checked = match kind {
        FormFieldKind::Checkbox => {
            let state = as_state.as_deref().or(value.as_deref()).unwrap_or("Off");
            !state.is_empty() && !state.eq_ignore_ascii_case("Off")
        }
        FormFieldKind::Radio => {
            if let Some(st) = as_state.as_deref() {
                !st.is_empty() && !st.eq_ignore_ascii_case("Off")
            } else if let (Some(v), Some(ev)) = (value.as_deref(), export_value.as_deref()) {
                v == ev
            } else {
                false
            }
        }
        _ => false,
    };

    FormFieldInfo {
        name: full_name,
        kind,
        page_index,
        rect,
        value,
        default_value,
        options: inh.opt.clone().unwrap_or_default(),
        export_value,
        is_checked,
        is_readonly: (inh.ff & FF_READ_ONLY) != 0,
        is_required: (inh.ff & FF_REQUIRED) != 0,
        is_multiline: (inh.ff & FF_MULTILINE) != 0,
        is_signed,
        flags: inh.ff,
        tooltip: inh.tu.clone(),
        default_appearance: inh.da.clone(),
        alignment: inh.q,
    }
}

fn walk_fields(
    doc: &Document,
    obj: &Object,
    parent_name: &str,
    parent_inh: &Inherited,
    annot_pages: &HashMap<ObjectId, usize>,
    page_map: &HashMap<ObjectId, usize>,
    seen: &mut HashSet<ObjectId>,
    out: &mut Vec<FormFieldInfo>,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let widget_id = obj.as_reference().ok();
    if let Some(id) = widget_id {
        if !seen.insert(id) {
            return;
        }
    }
    let Some(dict) = as_dict_any(resolve(doc, obj)) else {
        return;
    };

    let own_t = dict_get_text(doc, dict, b"T");
    let full_name = match (&own_t, parent_name.is_empty()) {
        (Some(t), true) => t.clone(),
        (Some(t), false) => format!("{parent_name}.{t}"),
        (None, _) => parent_name.to_string(),
    };

    let inh = merge_inherited(doc, dict, parent_inh);

    let kids = dict_get_array(doc, dict, b"Kids");
    if let Some(kids) = kids {
        if !kids.is_empty() {
            for kid in kids {
                walk_fields(
                    doc,
                    kid,
                    &full_name,
                    &inh,
                    annot_pages,
                    page_map,
                    seen,
                    out,
                    depth + 1,
                );
            }
            return;
        }
    }

    // Terminal field / widget
    out.push(build_field_info(
        doc,
        widget_id,
        dict,
        full_name,
        &inh,
        annot_pages,
        page_map,
    ));
}

/// Extract all AcroForm fields (with parent-child inheritance and page mapping).
pub fn extract_form_fields(doc: &Document) -> Vec<FormFieldInfo> {
    let annot_pages = build_annot_page_map(doc);
    let page_map = page_index_map(doc);
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    if let Ok(cat) = doc.catalog() {
        if let Some(acro) = dict_get_dict(doc, cat, b"AcroForm") {
            let root_inh = Inherited {
                da: dict_get_text(doc, acro, b"DA"),
                q: dict_get_i64(doc, acro, b"Q"),
                ..Default::default()
            };
            if let Some(fields) = dict_get_array(doc, acro, b"Fields") {
                for f in fields {
                    walk_fields(
                        doc,
                        f,
                        "",
                        &root_inh,
                        &annot_pages,
                        &page_map,
                        &mut seen,
                        &mut out,
                        0,
                    );
                }
            }
        }
    }

    out
}

// ---------------------------------------------------------------------------
// Appearance stream generation & AcroForm setup
// ---------------------------------------------------------------------------

/// Ensure `/Root /AcroForm` exists as an indirect dictionary with Helvetica &
/// ZapfDingbats in `/DR /Font`. Returns `(acro_id, helv_font_id, zadb_font_id)`.
fn ensure_acroform(doc: &mut Document) -> PdfResult<(ObjectId, ObjectId, ObjectId)> {
    let acro_id = match doc
        .catalog()?
        .get(b"AcroForm")
        .ok()
        .and_then(|o| o.as_reference().ok())
    {
        Some(id) if doc.objects.get(&id).and_then(as_dict_any).is_some() => id,
        _ => {
            let existing = doc
                .catalog()?
                .get(b"AcroForm")
                .ok()
                .and_then(as_dict_any)
                .cloned()
                .unwrap_or_default();
            let id = doc.add_object(Object::Dictionary(existing));
            doc.catalog_mut()?.set("AcroForm", Object::Reference(id));
            id
        }
    };

    // Ensure /DR /Font has /Helv and /ZaDb
    let existing_dr = doc
        .objects
        .get(&acro_id)
        .and_then(as_dict_any)
        .and_then(|a| dict_get_dict(doc, a, b"DR"))
        .cloned()
        .unwrap_or_default();
    let existing_fonts = dict_get_dict(doc, &existing_dr, b"Font")
        .cloned()
        .unwrap_or_default();

    let helv_id = match existing_fonts
        .get(b"Helv")
        .ok()
        .and_then(|o| o.as_reference().ok())
    {
        Some(id) => id,
        None => doc.add_object(Object::Dictionary(helvetica_font_dict())),
    };
    let zadb_id = match existing_fonts
        .get(b"ZaDb")
        .ok()
        .and_then(|o| o.as_reference().ok())
    {
        Some(id) => id,
        None => doc.add_object(Object::Dictionary(zapf_font_dict())),
    };

    let mut fonts = existing_fonts;
    fonts.set("Helv", Object::Reference(helv_id));
    fonts.set("ZaDb", Object::Reference(zadb_id));
    let mut dr = existing_dr;
    dr.set("Font", Object::Dictionary(fonts));

    let acro = doc.get_dictionary_mut(acro_id)?;
    acro.set("DR", Object::Dictionary(dr));
    if !acro.has(b"Fields") {
        acro.set("Fields", Object::Array(Vec::new()));
    }
    if !acro.has(b"DA") {
        acro.set("DA", literal("/Helv 11 Tf 0 g"));
    }
    acro.set("NeedAppearances", Object::Boolean(true));

    Ok((acro_id, helv_id, zadb_id))
}

fn make_form_xobject(
    rect: PdfRect,
    fonts: Vec<(&str, ObjectId)>,
    stream_bytes: Vec<u8>,
) -> Stream {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let mut font_dict = Dictionary::new();
    for (fname, fid) in fonts {
        font_dict.set(fname, Object::Reference(fid));
    }
    let mut resources = Dictionary::new();
    if !font_dict.is_empty() {
        resources.set("Font", Object::Dictionary(font_dict));
    }
    let mut dict = Dictionary::new();
    dict.set("Type", name("XObject"));
    dict.set("Subtype", name("Form"));
    dict.set("FormType", 1);
    dict.set("BBox", real_array(&[0.0, 0.0, w, h]));
    dict.set("Resources", Object::Dictionary(resources));
    Stream::new(dict, stream_bytes)
}

fn parse_da_font_size(da: Option<&str>) -> Option<f32> {
    let da = da?;
    let tokens: Vec<&str> = da.split_whitespace().collect();
    for i in 0..tokens.len() {
        if tokens[i] == "Tf" && i >= 1 {
            if let Ok(sz) = tokens[i - 1].parse::<f32>() {
                if sz > 0.0 {
                    return Some(sz);
                }
            }
        }
    }
    None
}

fn build_text_appearance(
    rect: PdfRect,
    value: &str,
    da: Option<&str>,
    alignment: Option<i64>,
    multiline: bool,
    helv_id: ObjectId,
) -> Stream {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let pad = 2.0_f32;
    let font_size = parse_da_font_size(da).unwrap_or_else(|| {
        if multiline {
            10.0_f32.min((h - 4.0).max(6.0))
        } else {
            (h * 0.65).clamp(6.0, 12.0)
        }
    });

    let mut content = String::new();
    // Subtle background & border
    content.push_str(&format!(
        "q\n0.96 0.97 1 rg\n0 0 {} {} re f\n0.6 0.6 0.6 RG 0.5 w\n0.25 0.25 {} {} re S\nQ\n",
        fmt_num(w),
        fmt_num(h),
        fmt_num((w - 0.5).max(0.5)),
        fmt_num((h - 0.5).max(0.5)),
    ));

    if !value.is_empty() {
        content.push_str("/Tx BMC\nq\n");
        content.push_str(&format!(
            "{} {} {} {} re W n\n",
            fmt_num(pad),
            fmt_num(pad),
            fmt_num((w - 2.0 * pad).max(1.0)),
            fmt_num((h - 2.0 * pad).max(1.0)),
        ));
        content.push_str(&format!("BT\n/Helv {} Tf\n0 g\n", fmt_num(font_size)));
        let align = alignment.unwrap_or(0);
        if multiline {
            let lines = wrap_text_lines(value, font_size, (w - 2.0 * pad).max(10.0));
            let leading = font_size * 1.2;
            let mut y = h - pad - font_size;
            for line in lines {
                let lw = helvetica_text_width(&line, font_size);
                let x = match align {
                    1 => ((w - lw) / 2.0).max(pad),
                    2 => (w - pad - lw).max(pad),
                    _ => pad,
                };
                content.push_str(&format!(
                    "1 0 0 1 {} {} Tm\n{} Tj\n",
                    fmt_num(x),
                    fmt_num(y),
                    pdf_literal(&line)
                ));
                y -= leading;
                if y < -font_size {
                    break;
                }
            }
        } else {
            let lw = helvetica_text_width(value, font_size);
            let x = match align {
                1 => ((w - lw) / 2.0).max(pad),
                2 => (w - pad - lw).max(pad),
                _ => pad,
            };
            let y = ((h - font_size * 0.72) / 2.0).max(pad);
            content.push_str(&format!(
                "1 0 0 1 {} {} Tm\n{} Tj\n",
                fmt_num(x),
                fmt_num(y),
                pdf_literal(value)
            ));
        }
        content.push_str("ET\nQ\nEMC\n");
    }

    make_form_xobject(rect, vec![("Helv", helv_id)], content.into_bytes())
}

fn build_checkbox_appearances(
    rect: PdfRect,
    zadb_id: ObjectId,
) -> (Stream, Stream) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let box_draw = format!(
        "q\n1 1 1 rg\n0 0 {} {} re f\n0.3 0.3 0.3 RG 1 w\n0.5 0.5 {} {} re S\nQ\n",
        fmt_num(w),
        fmt_num(h),
        fmt_num((w - 1.0).max(0.5)),
        fmt_num((h - 1.0).max(0.5)),
    );
    let off_stream = make_form_xobject(rect, vec![], box_draw.as_bytes().to_vec());

    let size = (w.min(h) * 0.75).max(6.0);
    let x = (w - size * 0.7) / 2.0;
    let y = (h - size * 0.75) / 2.0;
    // ZapfDingbats '4' (0x34) is the classic checkmark glyph.
    let on_content = format!(
        "{box_draw}q\nBT\n/ZaDb {} Tf\n0 g\n1 0 0 1 {} {} Tm\n(4) Tj\nET\nQ\n",
        fmt_num(size),
        fmt_num(x.max(1.0)),
        fmt_num(y.max(1.0)),
    );
    let on_stream = make_form_xobject(rect, vec![("ZaDb", zadb_id)], on_content.into_bytes());
    (on_stream, off_stream)
}

fn build_signature_appearance(rect: PdfRect, label: &str, helv_id: ObjectId) -> Stream {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let size = (h * 0.35).clamp(7.0, 11.0);
    let text = if label.is_empty() { "Sign Here" } else { label };
    let content = format!(
        "q\n0.98 0.98 0.94 rg\n0 0 {} {} re f\n0.45 0.5 0.65 RG 0.75 w\n0.5 0.5 {} {} re S\nBT\n/Helv {} Tf\n0.35 0.35 0.45 rg\n1 0 0 1 4 {} Tm\n{} Tj\nET\nQ\n",
        fmt_num(w),
        fmt_num(h),
        fmt_num((w - 1.0).max(0.5)),
        fmt_num((h - 1.0).max(0.5)),
        fmt_num(size),
        fmt_num(((h - size * 0.72) / 2.0).max(2.0)),
        pdf_literal(text),
    );
    make_form_xobject(rect, vec![("Helv", helv_id)], content.into_bytes())
}

// ---------------------------------------------------------------------------
// Field lookup by dotted name
// ---------------------------------------------------------------------------

struct FoundField {
    /// Object ID of the field dictionary (may also be the widget itself).
    field_id: ObjectId,
    /// Widget object IDs associated with this field.
    widget_ids: Vec<ObjectId>,
    ft: Option<Vec<u8>>,
    ff: u32,
    da: Option<String>,
    q: Option<i64>,
}

fn find_field_by_name(doc: &Document, target_name: &str) -> Option<FoundField> {
    let cat = doc.catalog().ok()?;
    let acro = dict_get_dict(doc, cat, b"AcroForm")?;
    let fields = dict_get_array(doc, acro, b"Fields")?;
    let root_inh = Inherited {
        da: dict_get_text(doc, acro, b"DA"),
        q: dict_get_i64(doc, acro, b"Q"),
        ..Default::default()
    };

    fn search(
        doc: &Document,
        obj: &Object,
        parent_name: &str,
        parent_inh: &Inherited,
        target: &str,
        seen: &mut HashSet<ObjectId>,
        depth: usize,
    ) -> Option<FoundField> {
        if depth > MAX_DEPTH {
            return None;
        }
        let id = obj.as_reference().ok()?;
        if !seen.insert(id) {
            return None;
        }
        let dict = doc.objects.get(&id).and_then(as_dict_any)?;
        let own_t = dict_get_text(doc, dict, b"T");
        let full_name = match (&own_t, parent_name.is_empty()) {
            (Some(t), true) => t.clone(),
            (Some(t), false) => format!("{parent_name}.{t}"),
            (None, _) => parent_name.to_string(),
        };
        let inh = merge_inherited(doc, dict, parent_inh);

        let kids = dict_get_array(doc, dict, b"Kids");
        if full_name == target {
            // Check if kids are widgets (no /T) or sub-fields (have /T)
            let mut widget_ids = Vec::new();
            if let Some(kids) = kids {
                let kids_are_widgets = kids.iter().all(|k| {
                    as_dict_any(resolve(doc, k))
                        .map(|kd| !kd.has(b"T"))
                        .unwrap_or(true)
                });
                if kids_are_widgets && !kids.is_empty() {
                    for k in kids {
                        if let Ok(kid) = k.as_reference() {
                            widget_ids.push(kid);
                        }
                    }
                }
            }
            if widget_ids.is_empty() {
                widget_ids.push(id);
            }
            return Some(FoundField {
                field_id: id,
                widget_ids,
                ft: inh.ft,
                ff: inh.ff,
                da: inh.da,
                q: inh.q,
            });
        }

        if let Some(kids) = kids {
            for kid in kids {
                if let Some(found) = search(doc, kid, &full_name, &inh, target, seen, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }

    let mut seen = HashSet::new();
    for f in fields {
        if let Some(found) = search(doc, f, "", &root_inh, target_name, &mut seen, 0) {
            return Some(found);
        }
    }
    None
}

/// Set the value of a text, dropdown, listbox, or button field by full dotted
/// name, regenerating `/AP /N` appearance stream(s) and setting
/// `/NeedAppearances true`.
pub fn set_field_value(doc: &mut Document, field_name: &str, value: &str) -> PdfResult<()> {
    let found = find_field_by_name(doc, field_name)
        .ok_or_else(|| PdfError::Other(format!("Form field '{field_name}' not found")))?;
    let (_, helv_id, zadb_id) = ensure_acroform(doc)?;

    let kind = classify_kind(found.ft.as_deref(), found.ff);
    if matches!(kind, FormFieldKind::Checkbox | FormFieldKind::Radio) {
        let checked = !value.is_empty()
            && !value.eq_ignore_ascii_case("off")
            && !value.eq_ignore_ascii_case("false")
            && value != "0";
        let _ = zadb_id;
        if kind == FormFieldKind::Radio {
            return set_radio(doc, field_name, checked.then_some(value));
        }
        return set_checkbox(doc, field_name, checked);
    }

    // Update /V on the field dictionary. Multi-select list boxes take newline-separated
    // values and store an array.
    let multi_select = kind == FormFieldKind::ListBox && (found.ff & FF_MULTI_SELECT) != 0;
    if multi_select {
        let items: Vec<Object> = value.split('\n').filter(|s| !s.is_empty()).map(literal).collect();
        doc.get_dictionary_mut(found.field_id)?.set("V", Object::Array(items));
    } else {
        doc.get_dictionary_mut(found.field_id)?.set("V", literal(value));
    }
    let shown_value = if multi_select { value.replace('\n', ", ") } else { value.to_string() };
    let value = shown_value.as_str();

    let multiline = (found.ff & FF_MULTILINE) != 0;
    for wid in found.widget_ids {
        let rect = doc
            .objects
            .get(&wid)
            .and_then(as_dict_any)
            .and_then(|d| d.get(b"Rect").ok())
            .and_then(|o| rect_of(doc, o))
            .unwrap_or(PdfRect::new(0.0, 0.0, 120.0, 20.0));
        let ap_stream = build_text_appearance(
            rect,
            value,
            found.da.as_deref(),
            found.q,
            multiline,
            helv_id,
        );
        let ap_id = doc.add_object(Object::Stream(ap_stream));
        let mut ap = Dictionary::new();
        ap.set("N", Object::Reference(ap_id));
        if let Some(wdict) = doc.objects.get_mut(&wid).and_then(as_dict_any_mut) {
            wdict.set("AP", Object::Dictionary(ap));
        }
    }

    Ok(())
}

/// Toggle a checkbox (or radio) field on or off, updating `/V`, `/AS`, and
/// ensuring `/AP /N` has both `Off` and `<export_value>` streams.
pub fn set_checkbox(doc: &mut Document, field_name: &str, checked: bool) -> PdfResult<()> {
    let found = find_field_by_name(doc, field_name)
        .ok_or_else(|| PdfError::Other(format!("Checkbox field '{field_name}' not found")))?;
    let (_, _, zadb_id) = ensure_acroform(doc)?;

    // Discover export value from first widget's /AP /N, defaulting to "Yes"
    let export_val = found
        .widget_ids
        .iter()
        .find_map(|wid| {
            doc.objects
                .get(wid)
                .and_then(as_dict_any)
                .and_then(|d| export_value_of(doc, d))
        })
        .unwrap_or_else(|| "Yes".to_string());

    let state_name = if checked {
        export_val.as_str()
    } else {
        "Off"
    };

    doc.get_dictionary_mut(found.field_id)?
        .set("V", name(state_name));

    for wid in found.widget_ids {
        let has_valid_ap = doc
            .objects
            .get(&wid)
            .and_then(as_dict_any)
            .and_then(|d| dict_get_dict(doc, d, b"AP"))
            .and_then(|ap| dict_get_dict(doc, ap, b"N"))
            .map(|n| n.has(b"Off") && n.has(export_val.as_bytes()))
            .unwrap_or(false);

        if !has_valid_ap {
            let rect = doc
                .objects
                .get(&wid)
                .and_then(as_dict_any)
                .and_then(|d| d.get(b"Rect").ok())
                .and_then(|o| rect_of(doc, o))
                .unwrap_or(PdfRect::new(0.0, 0.0, 14.0, 14.0));
            let (on_stream, off_stream) = build_checkbox_appearances(rect, zadb_id);
            let on_id = doc.add_object(Object::Stream(on_stream));
            let off_id = doc.add_object(Object::Stream(off_stream));
            let mut n_dict = Dictionary::new();
            n_dict.set(export_val.as_bytes().to_vec(), Object::Reference(on_id));
            n_dict.set("Off", Object::Reference(off_id));
            let mut ap = Dictionary::new();
            ap.set("N", Object::Dictionary(n_dict));
            if let Some(wdict) = doc.objects.get_mut(&wid).and_then(as_dict_any_mut) {
                wdict.set("AP", Object::Dictionary(ap));
            }
        }

        if let Some(wdict) = doc.objects.get_mut(&wid).and_then(as_dict_any_mut) {
            wdict.set("AS", name(state_name));
        }
    }

    Ok(())
}

/// Select one option of a radio group by its export value (`None` clears the group).
///
/// Sets the group's `/V`, the selected widget's `/AS` to the export value and every
/// sibling widget's `/AS` to `Off`. Selecting the already-selected option is a no-op
/// that keeps it selected.
pub fn set_radio(doc: &mut Document, field_name: &str, export_value: Option<&str>) -> PdfResult<()> {
    let found = find_field_by_name(doc, field_name)
        .ok_or_else(|| PdfError::Other(format!("Radio field '{field_name}' not found")))?;

    let widget_has_state = |doc: &Document, wid: ObjectId, state: &str| -> bool {
        doc.objects
            .get(&wid)
            .and_then(as_dict_any)
            .and_then(|d| dict_get_dict(doc, d, b"AP"))
            .and_then(|ap| dict_get_dict(doc, ap, b"N"))
            .map(|n| n.has(state.as_bytes()))
            .unwrap_or(false)
    };

    if let Some(ev) = export_value {
        if !found.widget_ids.iter().any(|w| widget_has_state(doc, *w, ev)) {
            return Err(PdfError::Other(format!("Radio group '{field_name}' has no option '{ev}'")));
        }
    }

    let value = export_value.unwrap_or("Off");
    doc.get_dictionary_mut(found.field_id)?.set("V", name(value));
    for wid in found.widget_ids {
        let state = match export_value {
            Some(ev) if widget_has_state(doc, wid, ev) => ev,
            _ => "Off",
        };
        if let Some(wdict) = doc.objects.get_mut(&wid).and_then(as_dict_any_mut) {
            wdict.set("AS", name(state));
        }
    }
    Ok(())
}

/// Add a new interactive AcroForm field + widget annotation to a page.
pub fn add_form_field(doc: &mut Document, field: &FormFieldInfo) -> PdfResult<()> {
    let page_id = page_id_at(doc, field.page_index)?;
    let (acro_id, helv_id, zadb_id) = ensure_acroform(doc)?;

    let mut flags = field.flags;
    if field.is_readonly {
        flags |= FF_READ_ONLY;
    }
    if field.is_required {
        flags |= FF_REQUIRED;
    }
    if field.is_multiline {
        flags |= FF_MULTILINE;
    }

    let ft = match &field.kind {
        FormFieldKind::Text => "Tx",
        FormFieldKind::Checkbox => "Btn",
        FormFieldKind::Radio => {
            flags |= FF_RADIO;
            "Btn"
        }
        FormFieldKind::Button => {
            flags |= FF_PUSHBUTTON;
            "Btn"
        }
        FormFieldKind::Dropdown => {
            flags |= FF_COMBO;
            "Ch"
        }
        FormFieldKind::ListBox => "Ch",
        FormFieldKind::Signature => "Sig",
        FormFieldKind::Unknown(s) if !s.is_empty() => s.as_str(),
        FormFieldKind::Unknown(_) => "Tx",
    };

    let mut widget = Dictionary::new();
    widget.set("Type", name("Annot"));
    widget.set("Subtype", name("Widget"));
    widget.set("FT", name(ft));
    widget.set("T", literal(&field.name));
    widget.set("Rect", rect_obj(&field.rect));
    widget.set("P", Object::Reference(page_id));
    widget.set("F", 4); // Print flag
    if flags != 0 {
        widget.set("Ff", flags as i64);
    }
    if let Some(tu) = &field.tooltip {
        widget.set("TU", literal(tu));
    }
    if let Some(q) = field.alignment {
        widget.set("Q", q);
    }
    let da = field
        .default_appearance
        .clone()
        .unwrap_or_else(|| "/Helv 11 Tf 0 g".to_string());
    if !matches!(field.kind, FormFieldKind::Signature) {
        widget.set("DA", literal(&da));
    }

    match field.kind {
        FormFieldKind::Checkbox | FormFieldKind::Radio => {
            let export_val = field
                .export_value
                .clone()
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Off"))
                .unwrap_or_else(|| "Yes".to_string());
            let state = if field.is_checked {
                export_val.as_str()
            } else {
                "Off"
            };
            widget.set("V", name(state));
            widget.set("AS", name(state));
            let (on_stream, off_stream) = build_checkbox_appearances(field.rect, zadb_id);
            let on_id = doc.add_object(Object::Stream(on_stream));
            let off_id = doc.add_object(Object::Stream(off_stream));
            let mut n_dict = Dictionary::new();
            n_dict.set(export_val.as_bytes().to_vec(), Object::Reference(on_id));
            n_dict.set("Off", Object::Reference(off_id));
            let mut ap = Dictionary::new();
            ap.set("N", Object::Dictionary(n_dict));
            widget.set("AP", Object::Dictionary(ap));
        }
        FormFieldKind::Dropdown | FormFieldKind::ListBox => {
            if !field.options.is_empty() {
                widget.set(
                    "Opt",
                    Object::Array(field.options.iter().map(|s| literal(s)).collect()),
                );
            }
            let val = field.value.as_deref().unwrap_or("");
            if let Some(v) = &field.value {
                widget.set("V", literal(v));
            }
            if let Some(dv) = &field.default_value {
                widget.set("DV", literal(dv));
            }
            let ap_stream = build_text_appearance(
                field.rect,
                val,
                Some(&da),
                field.alignment,
                false,
                helv_id,
            );
            let ap_id = doc.add_object(Object::Stream(ap_stream));
            let mut ap = Dictionary::new();
            ap.set("N", Object::Reference(ap_id));
            widget.set("AP", Object::Dictionary(ap));
        }
        FormFieldKind::Signature => {
            let label = field.tooltip.as_deref().unwrap_or(&field.name);
            let ap_stream = build_signature_appearance(field.rect, label, helv_id);
            let ap_id = doc.add_object(Object::Stream(ap_stream));
            let mut ap = Dictionary::new();
            ap.set("N", Object::Reference(ap_id));
            widget.set("AP", Object::Dictionary(ap));
            if let Ok(acro) = doc.get_dictionary_mut(acro_id) {
                acro.set("SigFlags", 3); // SignaturesExist | AppendOnly
            }
        }
        _ => {
            let val = field.value.as_deref().unwrap_or("");
            if let Some(v) = &field.value {
                widget.set("V", literal(v));
            }
            if let Some(dv) = &field.default_value {
                widget.set("DV", literal(dv));
            }
            let ap_stream = build_text_appearance(
                field.rect,
                val,
                Some(&da),
                field.alignment,
                field.is_multiline,
                helv_id,
            );
            let ap_id = doc.add_object(Object::Stream(ap_stream));
            let mut ap = Dictionary::new();
            ap.set("N", Object::Reference(ap_id));
            widget.set("AP", Object::Dictionary(ap));
        }
    }

    let widget_id = doc.add_object(Object::Dictionary(widget));
    push_to_array_entry(doc, page_id, b"Annots", Object::Reference(widget_id))?;
    push_to_array_entry(doc, acro_id, b"Fields", Object::Reference(widget_id))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::test_util::*;
    use lopdf::StringFormat;

    fn sample_field(name: &str, kind: FormFieldKind, rect: PdfRect) -> FormFieldInfo {
        FormFieldInfo {
            name: name.into(),
            kind,
            page_index: 0,
            rect,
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
        }
    }

    #[test]
    fn add_extract_and_update_fields() {
        let mut doc = make_doc(&["Form page 1", "Form page 2"]);

        let mut tf = sample_field("FullName", FormFieldKind::Text, PdfRect::new(72.0, 650.0, 272.0, 670.0));
        tf.value = Some("Alice".into());
        tf.tooltip = Some("Enter full name".into());
        add_form_field(&mut doc, &tf).unwrap();

        let mut cb = sample_field("Agree", FormFieldKind::Checkbox, PdfRect::new(72.0, 600.0, 88.0, 616.0));
        cb.is_checked = false;
        add_form_field(&mut doc, &cb).unwrap();

        let mut dd = sample_field("Country", FormFieldKind::Dropdown, PdfRect::new(72.0, 550.0, 220.0, 570.0));
        dd.options = vec!["USA".into(), "Canada".into(), "UK".into()];
        dd.value = Some("USA".into());
        dd.page_index = 1;
        add_form_field(&mut doc, &dd).unwrap();

        let sig = sample_field("ApplicantSig", FormFieldKind::Signature, PdfRect::new(72.0, 450.0, 272.0, 500.0));
        add_form_field(&mut doc, &sig).unwrap();

        let mut doc = roundtrip(&mut doc);
        let fields = extract_form_fields(&doc);
        assert_eq!(fields.len(), 4);
        assert_eq!(fields[0].name, "FullName");
        assert_eq!(fields[0].value.as_deref(), Some("Alice"));
        assert_eq!(fields[0].tooltip.as_deref(), Some("Enter full name"));
        assert_eq!(fields[1].name, "Agree");
        assert!(!fields[1].is_checked);
        assert_eq!(fields[2].name, "Country");
        assert_eq!(fields[2].page_index, 1);
        assert_eq!(fields[2].options, vec!["USA", "Canada", "UK"]);
        assert_eq!(fields[3].kind, FormFieldKind::Signature);
        assert!(!fields[3].is_signed);

        // Update values
        set_field_value(&mut doc, "FullName", "Bob Smith").unwrap();
        set_checkbox(&mut doc, "Agree", true).unwrap();
        set_field_value(&mut doc, "Country", "Canada").unwrap();

        let doc = roundtrip(&mut doc);
        let updated = extract_form_fields(&doc);
        assert_eq!(updated[0].value.as_deref(), Some("Bob Smith"));
        assert!(updated[1].is_checked);
        assert_eq!(updated[2].value.as_deref(), Some("Canada"));
    }

    #[test]
    fn inherits_parent_field_attributes_and_detects_signed_sig() {
        let mut doc = make_doc(&["Parent-child"]);
        let p0 = page_id_at(&doc, 0).unwrap();

        // Child widget inherits /FT /Tx, /Ff ReadOnly, /DA from parent "person"
        let mut child = Dictionary::new();
        child.set("Type", name("Annot"));
        child.set("Subtype", name("Widget"));
        child.set("T", literal("first"));
        child.set("V", literal("Jane"));
        child.set("Rect", real_array(&[10.0, 10.0, 110.0, 30.0]));
        child.set("P", Object::Reference(p0));
        let child_id = doc.add_object(Object::Dictionary(child));

        let mut parent = Dictionary::new();
        parent.set("FT", name("Tx"));
        parent.set("T", literal("person"));
        parent.set("Ff", 1); // ReadOnly
        parent.set("Kids", Object::Array(vec![Object::Reference(child_id)]));
        let parent_id = doc.add_object(Object::Dictionary(parent));

        // Signed signature
        let mut sig_v = Dictionary::new();
        sig_v.set("Type", name("Sig"));
        sig_v.set("Name", literal("Signer A"));
        sig_v.set("ByteRange", Object::Array(vec![0.into(), 10.into(), 20.into(), 30.into()]));
        sig_v.set("Contents", Object::String(vec![0xDE, 0xAD], StringFormat::Hexadecimal));
        let sig_v_id = doc.add_object(Object::Dictionary(sig_v));

        let mut sig = Dictionary::new();
        sig.set("Type", name("Annot"));
        sig.set("Subtype", name("Widget"));
        sig.set("FT", name("Sig"));
        sig.set("T", literal("ApprovedBy"));
        sig.set("V", Object::Reference(sig_v_id));
        sig.set("Rect", real_array(&[10.0, 50.0, 200.0, 100.0]));
        let sig_id = doc.add_object(Object::Dictionary(sig));

        push_to_array_entry(&mut doc, p0, b"Annots", Object::Reference(child_id)).unwrap();
        push_to_array_entry(&mut doc, p0, b"Annots", Object::Reference(sig_id)).unwrap();

        let mut acro = Dictionary::new();
        acro.set(
            "Fields",
            Object::Array(vec![Object::Reference(parent_id), Object::Reference(sig_id)]),
        );
        let acro_id = doc.add_object(Object::Dictionary(acro));
        doc.catalog_mut().unwrap().set("AcroForm", Object::Reference(acro_id));

        let fields = extract_form_fields(&doc);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].name, "person.first");
        assert_eq!(fields[0].kind, FormFieldKind::Text);
        assert!(fields[0].is_readonly);
        assert_eq!(fields[0].value.as_deref(), Some("Jane"));
        assert_eq!(fields[1].name, "ApprovedBy");
        assert!(fields[1].is_signed);
        assert_eq!(fields[1].value.as_deref(), Some("Signer A"));
    }

    /// Radio group: parent field `Color` with widgets Red / Blue / Green (each has its own /AP /N states).
    fn radio_doc() -> Document {
        let mut doc = make_doc(&["Radio"]);
        let pid = page_id_at(&doc, 0).unwrap();
        let parent_id = doc.new_object_id();
        let mut kids = Vec::new();
        for (i, ev) in ["Red", "Blue", "Green"].iter().enumerate() {
            let on = doc.add_object(Stream::new(Dictionary::new(), b"0 g".to_vec()));
            let off = doc.add_object(Stream::new(Dictionary::new(), b"".to_vec()));
            let mut n = Dictionary::new();
            n.set(ev.as_bytes().to_vec(), Object::Reference(on));
            n.set("Off", Object::Reference(off));
            let mut ap = Dictionary::new();
            ap.set("N", Object::Dictionary(n));
            let mut w = Dictionary::new();
            w.set("Type", name("Annot"));
            w.set("Subtype", name("Widget"));
            w.set("Parent", Object::Reference(parent_id));
            w.set("Rect", real_array(&[10.0 + 30.0 * i as f32, 10.0, 30.0 + 30.0 * i as f32, 30.0]));
            w.set("AP", Object::Dictionary(ap));
            w.set("AS", name(if i == 0 { "Red" } else { "Off" }));
            let wid = doc.add_object(Object::Dictionary(w));
            push_to_array_entry(&mut doc, pid, b"Annots", Object::Reference(wid)).unwrap();
            kids.push(Object::Reference(wid));
        }
        let mut parent = Dictionary::new();
        parent.set("FT", name("Btn"));
        parent.set("Ff", FF_RADIO as i64);
        parent.set("T", literal("Color"));
        parent.set("V", name("Red"));
        parent.set("Kids", Object::Array(kids));
        doc.objects.insert(parent_id, Object::Dictionary(parent));
        let mut acro = Dictionary::new();
        acro.set("Fields", Object::Array(vec![Object::Reference(parent_id)]));
        let acro_id = doc.add_object(Object::Dictionary(acro));
        doc.catalog_mut().unwrap().set("AcroForm", Object::Reference(acro_id));
        roundtrip(&mut doc)
    }

    fn radio_states(doc: &Document) -> Vec<(String, bool)> {
        extract_form_fields(doc)
            .into_iter()
            .map(|f| (f.export_value.unwrap(), f.is_checked))
            .collect()
    }

    #[test]
    fn radio_group_exposes_per_widget_export_values() {
        let doc = radio_doc();
        let fields = extract_form_fields(&doc);
        assert_eq!(fields.len(), 3);
        assert!(fields.iter().all(|f| f.name == "Color" && f.kind == FormFieldKind::Radio));
        assert_eq!(
            radio_states(&doc),
            vec![("Red".into(), true), ("Blue".into(), false), ("Green".into(), false)]
        );
    }

    #[test]
    fn set_radio_selects_one_and_clears_siblings() {
        let mut doc = radio_doc();
        set_radio(&mut doc, "Color", Some("Blue")).unwrap();
        let doc = roundtrip(&mut doc);
        assert_eq!(
            radio_states(&doc),
            vec![("Red".into(), false), ("Blue".into(), true), ("Green".into(), false)]
        );
        // Parent /V updated.
        let found = find_field_by_name(&doc, "Color").unwrap();
        let v = doc.get_dictionary(found.field_id).unwrap().get(b"V").unwrap().as_name().unwrap().to_vec();
        assert_eq!(v, b"Blue");
    }

    #[test]
    fn set_radio_reselect_keeps_selected_and_rejects_unknown() {
        let mut doc = radio_doc();
        set_radio(&mut doc, "Color", Some("Red")).unwrap();
        set_radio(&mut doc, "Color", Some("Red")).unwrap();
        assert_eq!(radio_states(&doc)[0], ("Red".into(), true));
        assert!(set_radio(&mut doc, "Color", Some("Purple")).is_err());
        assert!(set_radio(&mut doc, "Nope", Some("Red")).is_err());
        set_radio(&mut doc, "Color", None).unwrap();
        assert!(radio_states(&doc).iter().all(|(_, on)| !on));
    }

    #[test]
    fn set_field_value_routes_radio() {
        let mut doc = radio_doc();
        set_field_value(&mut doc, "Color", "Green").unwrap();
        assert_eq!(radio_states(&doc)[2], ("Green".into(), true));
        assert!(!radio_states(&doc)[0].1);
    }
}
