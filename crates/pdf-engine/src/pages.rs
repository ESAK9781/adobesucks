//! Document metadata, page tree inspection & page-level editing operations
//! (merge / split / rotate / delete / reorder / insert / crop / watermark / Bates).
//!
//! This module also hosts small `pub(crate)` lopdf helpers shared by the other
//! engine modules (`text`, `security`, `forms`, `annotations`).

use crate::types::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

pub(crate) const MAX_DEPTH: usize = 64;
static NULL_OBJECT: Object = Object::Null;

/// Follow indirect references (bounded) and return the target object.
/// Dangling references resolve to `Null`.
pub(crate) fn resolve<'a>(doc: &'a Document, mut obj: &'a Object) -> &'a Object {
    for _ in 0..MAX_DEPTH {
        match obj {
            Object::Reference(id) => match doc.objects.get(id) {
                Some(o) => obj = o,
                None => return &NULL_OBJECT,
            },
            _ => return obj,
        }
    }
    &NULL_OBJECT
}

/// Dictionary view of a dictionary or stream object.
pub(crate) fn as_dict_any(obj: &Object) -> Option<&Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

pub(crate) fn as_dict_any_mut(obj: &mut Object) -> Option<&mut Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&mut s.dict),
        _ => None,
    }
}

/// Get a resolved, non-null value from a dictionary.
pub(crate) fn dict_get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    dict.get(key)
        .ok()
        .map(|o| resolve(doc, o))
        .filter(|o| !matches!(o, Object::Null))
}

pub(crate) fn dict_get_dict<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    dict_get(doc, dict, key).and_then(as_dict_any)
}

pub(crate) fn dict_get_array<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Vec<Object>> {
    match dict_get(doc, dict, key)? {
        Object::Array(a) => Some(a),
        _ => None,
    }
}

pub(crate) fn dict_get_i64(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<i64> {
    match dict_get(doc, dict, key)? {
        Object::Integer(i) => Some(*i),
        Object::Real(r) => Some(*r as i64),
        _ => None,
    }
}

pub(crate) fn dict_get_name(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<Vec<u8>> {
    match dict_get(doc, dict, key)? {
        Object::Name(n) => Some(n.clone()),
        _ => None,
    }
}

pub(crate) fn dict_get_text(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<String> {
    dict_get(doc, dict, key).and_then(|o| obj_text(doc, o))
}

/// Numeric value of an object (integer or real), resolving references.
pub(crate) fn num(doc: &Document, obj: &Object) -> Option<f32> {
    match resolve(doc, obj) {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r as f32),
        _ => None,
    }
}

/// Human readable text of a string or name object.
pub(crate) fn obj_text(doc: &Document, obj: &Object) -> Option<String> {
    match resolve(doc, obj) {
        o @ Object::String(bytes, _) => Some(
            lopdf::decode_text_string(o).unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect()),
        ),
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        Object::Integer(i) => Some(i.to_string()),
        Object::Real(r) => Some(r.to_string()),
        Object::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Parse a 4-number rectangle array.
pub(crate) fn rect_of(doc: &Document, obj: &Object) -> Option<PdfRect> {
    match resolve(doc, obj) {
        Object::Array(a) if a.len() >= 4 => {
            let v: Vec<f32> = a.iter().take(4).filter_map(|o| num(doc, o)).collect();
            if v.len() == 4 {
                Some(PdfRect::new(v[0], v[1], v[2], v[3]))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn rect_obj(r: &PdfRect) -> Object {
    Object::Array(vec![r.x1.into(), r.y1.into(), r.x2.into(), r.y2.into()])
}

pub(crate) fn real_array(vals: &[f32]) -> Object {
    Object::Array(vals.iter().map(|&v| Object::from(v)).collect())
}

pub(crate) fn page_ids(doc: &Document) -> Vec<ObjectId> {
    doc.get_pages().values().copied().collect()
}

pub(crate) fn page_id_at(doc: &Document, index: usize) -> PdfResult<ObjectId> {
    let ids = page_ids(doc);
    ids.get(index).copied().ok_or(PdfError::InvalidPage(index, ids.len()))
}

pub(crate) fn page_index_map(doc: &Document) -> HashMap<ObjectId, usize> {
    page_ids(doc).into_iter().enumerate().map(|(i, id)| (id, i)).collect()
}

/// Raw (unresolved) inheritable page attribute, walking up `/Parent`.
pub(crate) fn inherited_raw(doc: &Document, page_id: ObjectId, key: &[u8]) -> Option<Object> {
    let mut current = Some(page_id);
    let mut seen = HashSet::new();
    while let Some(id) = current {
        if !seen.insert(id) || seen.len() > MAX_DEPTH {
            break;
        }
        let dict = doc.get_object(id).ok().and_then(as_dict_any)?;
        if let Ok(v) = dict.get(key) {
            if !matches!(resolve(doc, v), Object::Null) {
                return Some(v.clone());
            }
        }
        current = dict.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
    }
    None
}

/// Resolved inheritable page attribute.
pub(crate) fn inherited<'a>(doc: &'a Document, page_id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut current = Some(page_id);
    let mut depth = 0;
    while let Some(id) = current {
        depth += 1;
        if depth > MAX_DEPTH {
            break;
        }
        let dict = doc.get_object(id).ok().and_then(as_dict_any)?;
        if let Some(v) = dict_get(doc, dict, key) {
            return Some(v);
        }
        current = dict.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
    }
    None
}

/// (MediaBox, effective CropBox) of a page. CropBox is clipped to MediaBox.
pub(crate) fn page_boxes(doc: &Document, page_id: ObjectId) -> (PdfRect, PdfRect) {
    let media = inherited(doc, page_id, b"MediaBox")
        .and_then(|o| rect_of(doc, o))
        .filter(|r| r.width() > 0.0 && r.height() > 0.0)
        .unwrap_or(PdfRect::new(0.0, 0.0, 612.0, 792.0));
    let crop = inherited(doc, page_id, b"CropBox")
        .and_then(|o| rect_of(doc, o))
        .map(|c| PdfRect {
            x1: c.x1.max(media.x1),
            y1: c.y1.max(media.y1),
            x2: c.x2.min(media.x2),
            y2: c.y2.min(media.y2),
        })
        .filter(|r| r.x2 > r.x1 && r.y2 > r.y1)
        .unwrap_or(media);
    (media, crop)
}

pub(crate) fn page_rotation(doc: &Document, page_id: ObjectId) -> i32 {
    let r = inherited(doc, page_id, b"Rotate").and_then(|o| num(doc, o)).unwrap_or(0.0) as i32;
    let r = r.rem_euclid(360);
    // Snap to multiples of 90 as required by the spec.
    (r / 90) * 90
}

/// Compact number formatting for content streams.
pub(crate) fn fmt_num(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".into() } else { s.to_string() }
}

/// Encode text as WinAnsi bytes (unsupported chars become `?`).
pub(crate) fn winansi_bytes(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| match c {
            '\u{20}'..='\u{7e}' | '\t' | '\n' | '\r' => c as u8,
            '\u{a0}'..='\u{ff}' => c as u32 as u8,
            '€' => 0x80,
            '‚' => 0x82,
            '„' => 0x84,
            '…' => 0x85,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '™' => 0x99,
            _ => b'?',
        })
        .collect()
}

/// A PDF literal string `( ... )` safe to embed in an ASCII content stream.
pub(crate) fn pdf_literal(text: &str) -> String {
    pdf_literal_bytes(&winansi_bytes(text))
}

pub(crate) fn pdf_literal_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('(');
    for &b in bytes {
        match b {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{:03o}", b)),
        }
    }
    out.push(')');
    out
}

/// Helvetica advance widths (1/1000 em) for WinAnsi codes 32..=126.
const HELVETICA_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // 32-47
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, // 48-63
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, // 64-79
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, // 80-95
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, // 96-111
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, // 112-126
];

pub(crate) fn helvetica_code_width(code: u8) -> f32 {
    if (32..=126).contains(&code) {
        HELVETICA_WIDTHS[(code - 32) as usize] as f32
    } else {
        556.0
    }
}

/// Width of `text` in Helvetica at `font_size` points.
pub(crate) fn helvetica_text_width(text: &str, font_size: f32) -> f32 {
    winansi_bytes(text).iter().map(|&b| helvetica_code_width(b)).sum::<f32>() * font_size / 1000.0
}

/// Greedy word-wrap using Helvetica metrics. Explicit newlines are honored.
pub(crate) fn wrap_text_lines(text: &str, font_size: f32, max_width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let para = para.trim_end_matches('\r');
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && helvetica_text_width(&candidate, font_size) > max_width {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

pub(crate) fn helvetica_font_dict() -> Dictionary {
    let mut d = Dictionary::new();
    d.set("Type", Object::Name(b"Font".to_vec()));
    d.set("Subtype", Object::Name(b"Type1".to_vec()));
    d.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
    d.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    d
}

pub(crate) fn zapf_font_dict() -> Dictionary {
    let mut d = Dictionary::new();
    d.set("Type", Object::Name(b"Font".to_vec()));
    d.set("Subtype", Object::Name(b"Type1".to_vec()));
    d.set("BaseFont", Object::Name(b"ZapfDingbats".to_vec()));
    d
}

pub(crate) fn name(n: &str) -> Object {
    Object::Name(n.as_bytes().to_vec())
}

pub(crate) fn literal(s: &str) -> Object {
    lopdf::text_string(s)
}

pub(crate) fn pdf_date_now() -> String {
    chrono::Local::now().format("D:%Y%m%d%H%M%S").to_string()
}

/// Add an entry to a page's resource category (e.g. `Font`, `ExtGState`),
/// copying inherited/shared resource dictionaries so other pages are unaffected.
/// Returns the resource name actually used (suffixed if `base` was taken by a
/// different object).
pub(crate) fn add_page_resource(
    doc: &mut Document,
    page_id: ObjectId,
    category: &[u8],
    base: &str,
    value: Object,
) -> PdfResult<String> {
    let mut res = inherited(doc, page_id, b"Resources").and_then(as_dict_any).cloned().unwrap_or_default();
    let mut cat = dict_get_dict(doc, &res, category).cloned().unwrap_or_default();
    let mut chosen = base.to_string();
    let mut n = 1;
    while let Ok(existing) = cat.get(chosen.as_bytes()) {
        if *existing == value {
            break;
        }
        chosen = format!("{base}{n}");
        n += 1;
    }
    cat.set(chosen.as_bytes().to_vec(), value);
    res.set(category.to_vec(), Object::Dictionary(cat));
    doc.get_dictionary_mut(page_id)?.set("Resources", Object::Dictionary(res));
    Ok(chosen)
}

/// Wrap existing page content in `q ... Q` and append `content` afterwards so
/// that it draws in a clean default graphics state.
pub(crate) fn wrap_and_append_content(doc: &mut Document, page_id: ObjectId, content: Vec<u8>) -> PdfResult<()> {
    let existing = doc.get_page_contents(page_id);
    let mut arr = Vec::with_capacity(existing.len() + 2);
    if !existing.is_empty() {
        let q = doc.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
        arr.push(Object::Reference(q));
        arr.extend(existing.into_iter().map(Object::Reference));
    }
    let mut tail = Vec::with_capacity(content.len() + 4);
    if !arr.is_empty() {
        tail.extend_from_slice(b"\nQ\n");
    }
    tail.extend_from_slice(&content);
    let tail_id = doc.add_object(Stream::new(Dictionary::new(), tail));
    arr.push(Object::Reference(tail_id));
    doc.get_dictionary_mut(page_id)?.set("Contents", Object::Array(arr));
    Ok(())
}

/// The entries of a page's `/Annots` array (cloned, unresolved).
pub(crate) fn page_annots(doc: &Document, page_id: ObjectId) -> Vec<Object> {
    doc.get_dictionary(page_id)
        .ok()
        .and_then(|p| dict_get_array(doc, p, b"Annots"))
        .cloned()
        .unwrap_or_default()
}

/// Replace a page's `/Annots` entries, updating an indirect array in place.
pub(crate) fn set_page_annots(doc: &mut Document, page_id: ObjectId, entries: Vec<Object>) -> PdfResult<()> {
    let indirect = doc
        .get_dictionary(page_id)?
        .get(b"Annots")
        .ok()
        .and_then(|o| o.as_reference().ok())
        .filter(|id| matches!(doc.objects.get(id), Some(Object::Array(_))));
    match indirect {
        Some(id) => {
            doc.objects.insert(id, Object::Array(entries));
        }
        None => {
            let page = doc.get_dictionary_mut(page_id)?;
            if entries.is_empty() {
                page.remove(b"Annots");
            } else {
                page.set("Annots", Object::Array(entries));
            }
        }
    }
    Ok(())
}

/// Push a value onto an array entry `key` of the dictionary object `holder`,
/// handling indirect arrays and creating the array if missing.
pub(crate) fn push_to_array_entry(doc: &mut Document, holder: ObjectId, key: &[u8], value: Object) -> PdfResult<()> {
    let indirect = doc
        .get_object(holder)
        .ok()
        .and_then(as_dict_any)
        .and_then(|d| d.get(key).ok())
        .and_then(|o| o.as_reference().ok())
        .filter(|id| matches!(doc.objects.get(id), Some(Object::Array(_))));
    if let Some(id) = indirect {
        if let Some(Object::Array(a)) = doc.objects.get_mut(&id) {
            a.push(value);
        }
        return Ok(());
    }
    let dict = doc
        .get_object_mut(holder)
        .ok()
        .and_then(as_dict_any_mut)
        .ok_or_else(|| PdfError::Other("holder is not a dictionary".into()))?;
    match dict.get_mut(key) {
        Ok(Object::Array(a)) => a.push(value),
        _ => dict.set(key.to_vec(), Object::Array(vec![value])),
    }
    Ok(())
}

/// Ids of annotation objects on a page.
pub(crate) fn page_annot_ids(doc: &Document, page_id: ObjectId) -> Vec<ObjectId> {
    page_annots(doc, page_id).iter().filter_map(|o| o.as_reference().ok()).collect()
}

fn root_pages_id(doc: &Document) -> PdfResult<ObjectId> {
    Ok(doc.catalog()?.get(b"Pages")?.as_reference()?)
}

/// Copy inheritable attributes from ancestors directly onto the page.
fn materialize_inherited(doc: &mut Document, page_id: ObjectId) -> PdfResult<()> {
    for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
        let has_own = doc.get_dictionary(page_id)?.has(key);
        if !has_own {
            if let Some(v) = inherited_raw(doc, page_id, key) {
                doc.get_dictionary_mut(page_id)?.set(key.to_vec(), v);
            }
        }
    }
    Ok(())
}

/// Collect intermediate `/Pages` node ids below (excluding) `root`.
fn intermediate_page_nodes(doc: &Document, root: ObjectId) -> Vec<ObjectId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(dict) = doc.objects.get(&id).and_then(as_dict_any) else { continue };
        if let Some(kids) = dict_get_array(doc, dict, b"Kids") {
            for k in kids {
                if let Ok(kid) = k.as_reference() {
                    let is_node = doc
                        .objects
                        .get(&kid)
                        .and_then(as_dict_any)
                        .map(|d| d.has_type(b"Pages") || (d.has(b"Kids") && !d.has_type(b"Page")))
                        .unwrap_or(false);
                    if is_node {
                        out.push(kid);
                        stack.push(kid);
                    }
                }
            }
        }
    }
    out
}

/// Rebuild the page tree as a single flat `/Pages` node holding `order`.
fn flatten_page_tree(doc: &mut Document, order: &[ObjectId]) -> PdfResult<()> {
    let root = root_pages_id(doc)?;
    for &pid in order {
        materialize_inherited(doc, pid)?;
    }
    for node in intermediate_page_nodes(doc, root) {
        doc.objects.remove(&node);
    }
    for &pid in order {
        doc.get_dictionary_mut(pid)?.set("Parent", Object::Reference(root));
    }
    let root_dict = doc.get_dictionary_mut(root)?;
    root_dict.set("Type", name("Pages"));
    root_dict.set("Kids", Object::Array(order.iter().map(|&i| Object::Reference(i)).collect()));
    root_dict.set("Count", order.len() as i64);
    Ok(())
}

/// Remove references to deleted widget annotations from the AcroForm field
/// tree, dropping fields that end up with no widgets.
fn prune_fields_for_removed_widgets(doc: &mut Document, removed: &HashSet<ObjectId>) {
    if removed.is_empty() {
        return;
    }
    let Some(acro_id_or_none) = doc.catalog().ok().and_then(|c| c.get(b"AcroForm").ok()).cloned() else { return };

    // Returns true if the node should be kept.
    fn prune(doc: &mut Document, node: ObjectId, removed: &HashSet<ObjectId>, depth: usize) -> bool {
        if removed.contains(&node) {
            return false;
        }
        if depth > MAX_DEPTH {
            return true;
        }
        let kids: Option<Vec<Object>> = doc
            .objects
            .get(&node)
            .and_then(as_dict_any)
            .and_then(|d| dict_get_array(doc, d, b"Kids"))
            .cloned();
        let Some(kids) = kids else { return true };
        if kids.is_empty() {
            return true;
        }
        let mut kept = Vec::new();
        for k in kids {
            match k.as_reference() {
                Ok(kid) => {
                    if prune(doc, kid, removed, depth + 1) {
                        kept.push(k);
                    }
                }
                Err(_) => kept.push(k),
            }
        }
        let empty = kept.is_empty();
        if let Some(d) = doc.objects.get_mut(&node).and_then(as_dict_any_mut) {
            d.set("Kids", Object::Array(kept));
        }
        !empty
    }

    let fields: Vec<Object> = {
        let acro = match &acro_id_or_none {
            Object::Reference(id) => doc.objects.get(id).and_then(as_dict_any),
            Object::Dictionary(d) => Some(d),
            _ => None,
        };
        acro.and_then(|a| dict_get_array(doc, a, b"Fields")).cloned().unwrap_or_default()
    };
    let mut kept = Vec::new();
    for f in fields {
        match f.as_reference() {
            Ok(id) => {
                if prune(doc, id, removed, 0) {
                    kept.push(f);
                }
            }
            Err(_) => kept.push(f),
        }
    }
    let fields_obj = Object::Array(kept);
    match acro_id_or_none {
        Object::Reference(id) => {
            if let Some(d) = doc.objects.get_mut(&id).and_then(as_dict_any_mut) {
                d.set("Fields", fields_obj);
            }
        }
        Object::Dictionary(_) => {
            if let Ok(cat) = doc.catalog_mut() {
                if let Ok(Object::Dictionary(d)) = cat.get_mut(b"AcroForm") {
                    d.set("Fields", fields_obj);
                }
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Metadata
// ---------------------------------------------------------------------------

fn info_dict(doc: &Document) -> Option<&Dictionary> {
    dict_get_dict(doc, &doc.trailer, b"Info")
}

pub fn extract_metadata(doc: &Document, file_size_bytes: u64) -> DocumentMetadata {
    let info = info_dict(doc);
    let get = |k: &[u8]| info.and_then(|i| dict_get_text(doc, i, k)).filter(|s| !s.is_empty());
    DocumentMetadata {
        title: get(b"Title"),
        author: get(b"Author"),
        subject: get(b"Subject"),
        keywords: get(b"Keywords"),
        creator: get(b"Creator"),
        producer: get(b"Producer"),
        creation_date: get(b"CreationDate"),
        mod_date: get(b"ModDate"),
        pdf_version: doc.version.clone(),
        page_count: doc.get_pages().len(),
        file_size_bytes,
    }
}

/// Write the `/Info` dictionary. `Some` values are set, `None` values are removed.
pub fn set_metadata(doc: &mut Document, meta: &DocumentMetadata) -> PdfResult<()> {
    let info_id = match doc.trailer.get(b"Info").ok().and_then(|o| o.as_reference().ok()) {
        Some(id) if doc.objects.get(&id).and_then(as_dict_any).is_some() => id,
        _ => {
            let existing = doc.trailer.get(b"Info").ok().and_then(as_dict_any).cloned().unwrap_or_default();
            let id = doc.add_object(Object::Dictionary(existing));
            doc.trailer.set("Info", Object::Reference(id));
            id
        }
    };
    let info = doc
        .objects
        .get_mut(&info_id)
        .and_then(as_dict_any_mut)
        .ok_or_else(|| PdfError::Other("Info is not a dictionary".into()))?;
    let fields: [(&str, &Option<String>); 8] = [
        ("Title", &meta.title),
        ("Author", &meta.author),
        ("Subject", &meta.subject),
        ("Keywords", &meta.keywords),
        ("Creator", &meta.creator),
        ("Producer", &meta.producer),
        ("CreationDate", &meta.creation_date),
        ("ModDate", &meta.mod_date),
    ];
    for (key, val) in fields {
        match val {
            Some(v) => info.set(key, literal(v)),
            None => {
                info.remove(key.as_bytes());
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Page info & outline
// ---------------------------------------------------------------------------

/// Page sizes (effective CropBox, unrotated) and `/Rotate` for every page.
pub fn list_page_infos(doc: &Document) -> Vec<PageInfo> {
    page_ids(doc)
        .into_iter()
        .enumerate()
        .map(|(index, pid)| {
            let (_, crop) = page_boxes(doc, pid);
            PageInfo {
                index,
                width_pt: crop.width(),
                height_pt: crop.height(),
                rotation: page_rotation(doc, pid),
                origin_x: crop.x1,
                origin_y: crop.y1,
            }
        })
        .collect()
}

fn lookup_name_tree<'a>(doc: &'a Document, node: &'a Dictionary, key: &[u8], depth: usize) -> Option<&'a Object> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(names) = dict_get_array(doc, node, b"Names") {
        for pair in names.chunks(2) {
            if pair.len() == 2 {
                if let Object::String(k, _) = resolve(doc, &pair[0]) {
                    if k.as_slice() == key {
                        return Some(resolve(doc, &pair[1]));
                    }
                }
            }
        }
    }
    if let Some(kids) = dict_get_array(doc, node, b"Kids") {
        for kid in kids {
            if let Some(kd) = as_dict_any(resolve(doc, kid)) {
                if let Some(v) = lookup_name_tree(doc, kd, key, depth + 1) {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn named_destination<'a>(doc: &'a Document, key: &[u8]) -> Option<&'a Object> {
    let catalog = doc.catalog().ok()?;
    // PDF 1.1 style /Dests dictionary keyed by name.
    if let Some(dests) = dict_get_dict(doc, catalog, b"Dests") {
        if let Some(v) = dict_get(doc, dests, key) {
            return Some(v);
        }
    }
    let names = dict_get_dict(doc, catalog, b"Names")?;
    let tree = dict_get_dict(doc, names, b"Dests")?;
    lookup_name_tree(doc, tree, key, 0)
}

/// Resolve a destination (array, name, string or `<< /D ... >>`) to a 0-based page index.
pub(crate) fn resolve_dest_page(doc: &Document, dest: &Object, pages: &HashMap<ObjectId, usize>, depth: usize) -> Option<usize> {
    if depth > 8 {
        return None;
    }
    match dest {
        Object::Reference(_) => resolve_dest_page(doc, resolve(doc, dest), pages, depth + 1),
        Object::Array(a) => match a.first()? {
            Object::Reference(id) => pages.get(id).copied(),
            Object::Integer(i) if *i >= 0 => Some(*i as usize),
            _ => None,
        },
        Object::Name(n) | Object::String(n, _) => {
            let target = named_destination(doc, n)?;
            resolve_dest_page(doc, target, pages, depth + 1)
        }
        Object::Dictionary(d) => resolve_dest_page(doc, d.get(b"D").ok()?, pages, depth + 1),
        _ => None,
    }
}

fn outline_item_page(doc: &Document, item: &Dictionary, pages: &HashMap<ObjectId, usize>) -> Option<usize> {
    if let Ok(dest) = item.get(b"Dest") {
        if let Some(p) = resolve_dest_page(doc, dest, pages, 0) {
            return Some(p);
        }
    }
    let action = dict_get_dict(doc, item, b"A")?;
    match dict_get_name(doc, action, b"S").as_deref() {
        Some(b"GoTo") | None => resolve_dest_page(doc, action.get(b"D").ok()?, pages, 0),
        _ => None,
    }
}

fn walk_outline(
    doc: &Document,
    first: Option<&Object>,
    pages: &HashMap<ObjectId, usize>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> Vec<OutlineItem> {
    let mut out = Vec::new();
    if depth > MAX_DEPTH {
        return out;
    }
    let mut cur = first.cloned();
    while let Some(obj) = cur {
        if let Object::Reference(id) = obj {
            if !seen.insert(id) {
                break;
            }
        }
        let Some(item) = as_dict_any(resolve(doc, &obj)) else { break };
        let title = dict_get_text(doc, item, b"Title").unwrap_or_default();
        let page_index = outline_item_page(doc, item, pages);
        let children = walk_outline(doc, item.get(b"First").ok(), pages, seen, depth + 1);
        out.push(OutlineItem { title, page_index, children });
        cur = item.get(b"Next").ok().cloned();
    }
    out
}

pub fn extract_outline(doc: &Document) -> Vec<OutlineItem> {
    let Some(outlines) = doc.catalog().ok().and_then(|c| dict_get_dict(doc, c, b"Outlines")) else {
        return Vec::new();
    };
    let pages = page_index_map(doc);
    let mut seen = HashSet::new();
    walk_outline(doc, outlines.get(b"First").ok(), &pages, &mut seen, 0)
}

// ---------------------------------------------------------------------------
// Merge / split
// ---------------------------------------------------------------------------

/// Merge documents in order into a brand-new document. Page objects (with
/// their resources and annotations) are copied, AcroForm fields are combined
/// (top-level name collisions are renamed with a `_N` suffix), and `/DR`
/// resources are merged.
pub fn merge_documents(docs: &[Document]) -> PdfResult<Document> {
    if docs.is_empty() {
        return Err(PdfError::Other("No documents to merge".into()));
    }
    let mut out = Document::with_version("1.7");
    let mut next_id: u32 = 1;
    let mut all_pages: Vec<ObjectId> = Vec::new();
    let mut all_fields: Vec<Object> = Vec::new();
    let mut field_names: HashSet<String> = HashSet::new();
    let mut dr = Dictionary::new();
    let mut da: Option<Object> = None;
    let mut sig_flags: i64 = 0;

    for (doc_idx, src) in docs.iter().enumerate() {
        let mut d = src.clone();
        d.renumber_objects_with(next_id);
        next_id = d.max_id + 1;

        let pids = page_ids(&d);
        for &pid in &pids {
            materialize_inherited(&mut d, pid)?;
        }

        // AcroForm
        let catalog = d.catalog().ok().cloned().unwrap_or_default();
        if let Some(acro) = dict_get_dict(&d, &catalog, b"AcroForm").cloned() {
            let fields = dict_get_array(&d, &acro, b"Fields").cloned().unwrap_or_default();
            let mut renames = Vec::new();
            for f in &fields {
                if let Ok(fid) = f.as_reference() {
                    let t = d.objects.get(&fid).and_then(as_dict_any).and_then(|fd| dict_get_text(&d, fd, b"T"));
                    if let Some(t) = t {
                        if !field_names.insert(t.clone()) {
                            let new_name = format!("{t}_{}", doc_idx + 1);
                            field_names.insert(new_name.clone());
                            renames.push((fid, new_name));
                        }
                    }
                }
                all_fields.push(f.clone());
            }
            for (fid, n) in renames {
                if let Some(fd) = d.objects.get_mut(&fid).and_then(as_dict_any_mut) {
                    fd.set("T", literal(&n));
                }
            }
            if let Some(src_dr) = dict_get_dict(&d, &acro, b"DR") {
                for (cat, val) in src_dr.iter() {
                    if let Some(sub) = as_dict_any(resolve(&d, val)) {
                        let mut merged = match dr.get(cat) {
                            Ok(Object::Dictionary(m)) => m.clone(),
                            _ => Dictionary::new(),
                        };
                        for (k, v) in sub.iter() {
                            if !merged.has(k) {
                                merged.set(k.clone(), v.clone());
                            }
                        }
                        dr.set(cat.clone(), Object::Dictionary(merged));
                    }
                }
            }
            if da.is_none() {
                da = dict_get(&d, &acro, b"DA").cloned();
            }
            sig_flags |= dict_get_i64(&d, &acro, b"SigFlags").unwrap_or(0);
        }

        // Drop the source catalog and page-tree nodes; everything else moves over.
        let root_id = d.trailer.get(b"Root").ok().and_then(|o| o.as_reference().ok());
        let tree_nodes = d
            .catalog()
            .ok()
            .and_then(|c| c.get(b"Pages").ok())
            .and_then(|p| p.as_reference().ok())
            .map(|r| {
                let mut v = intermediate_page_nodes(&d, r);
                v.push(r);
                v
            })
            .unwrap_or_default();
        if let Some(r) = root_id {
            d.objects.remove(&r);
        }
        for n in tree_nodes {
            d.objects.remove(&n);
        }
        for (id, obj) in std::mem::take(&mut d.objects) {
            out.objects.insert(id, obj);
        }
        all_pages.extend(pids);
    }

    out.max_id = next_id.saturating_sub(1).max(out.objects.keys().map(|k| k.0).max().unwrap_or(0));
    let pages_id = out.new_object_id();
    for &pid in &all_pages {
        if let Ok(p) = out.get_dictionary_mut(pid) {
            p.set("Parent", Object::Reference(pages_id));
        }
    }
    let mut pages = Dictionary::new();
    pages.set("Type", name("Pages"));
    pages.set("Kids", Object::Array(all_pages.iter().map(|&p| Object::Reference(p)).collect()));
    pages.set("Count", all_pages.len() as i64);
    out.objects.insert(pages_id, Object::Dictionary(pages));

    let mut catalog = Dictionary::new();
    catalog.set("Type", name("Catalog"));
    catalog.set("Pages", Object::Reference(pages_id));
    if !all_fields.is_empty() {
        let mut acro = Dictionary::new();
        acro.set("Fields", Object::Array(all_fields));
        if !dr.is_empty() {
            acro.set("DR", Object::Dictionary(dr));
        }
        if let Some(da) = da {
            acro.set("DA", da);
        }
        if sig_flags != 0 {
            acro.set("SigFlags", sig_flags);
        }
        let acro_id = out.add_object(Object::Dictionary(acro));
        catalog.set("AcroForm", Object::Reference(acro_id));
    }
    let catalog_id = out.add_object(Object::Dictionary(catalog));
    out.trailer.set("Root", Object::Reference(catalog_id));
    out.prune_objects();
    Ok(out)
}

/// Split into one document per inclusive 0-based page range.
pub fn split_document(doc: &Document, ranges: &[(usize, usize)]) -> PdfResult<Vec<Document>> {
    let count = doc.get_pages().len();
    let mut out = Vec::with_capacity(ranges.len());
    for &(start, end) in ranges {
        if start > end {
            return Err(PdfError::Other(format!("Invalid page range {start}..={end}")));
        }
        if end >= count {
            return Err(PdfError::InvalidPage(end, count));
        }
        let mut part = doc.clone();
        let remove: Vec<usize> = (0..count).filter(|i| *i < start || *i > end).collect();
        if !remove.is_empty() {
            delete_pages(&mut part, &remove)?;
        }
        out.push(part);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Page edits
// ---------------------------------------------------------------------------

pub fn rotate_page(doc: &mut Document, page_index: usize, delta_deg: i32) -> PdfResult<()> {
    if delta_deg % 90 != 0 {
        return Err(PdfError::Other(format!("Rotation must be a multiple of 90 degrees (got {delta_deg})")));
    }
    let pid = page_id_at(doc, page_index)?;
    let new_rot = (page_rotation(doc, pid) + delta_deg).rem_euclid(360);
    doc.get_dictionary_mut(pid)?.set("Rotate", new_rot as i64);
    Ok(())
}

pub fn delete_pages(doc: &mut Document, page_indices: &[usize]) -> PdfResult<()> {
    let ids = page_ids(doc);
    let mut to_delete = HashSet::new();
    for &i in page_indices {
        if i >= ids.len() {
            return Err(PdfError::InvalidPage(i, ids.len()));
        }
        to_delete.insert(i);
    }
    if to_delete.is_empty() {
        return Ok(());
    }
    if to_delete.len() >= ids.len() {
        return Err(PdfError::Other("Cannot delete every page of a document".into()));
    }
    let remaining: Vec<ObjectId> =
        ids.iter().enumerate().filter(|(i, _)| !to_delete.contains(i)).map(|(_, id)| *id).collect();
    let mut removed_annots = HashSet::new();
    for (i, &pid) in ids.iter().enumerate() {
        if to_delete.contains(&i) {
            removed_annots.extend(page_annot_ids(doc, pid));
        }
    }
    // Keep annotations that are still placed on a surviving page.
    for &pid in &remaining {
        for a in page_annot_ids(doc, pid) {
            removed_annots.remove(&a);
        }
    }
    flatten_page_tree(doc, &remaining)?;
    for (i, pid) in ids.iter().enumerate() {
        if to_delete.contains(&i) {
            doc.objects.remove(pid);
        }
    }
    for a in &removed_annots {
        doc.objects.remove(a);
    }
    prune_fields_for_removed_widgets(doc, &removed_annots);
    doc.prune_objects();
    Ok(())
}

pub fn reorder_pages(doc: &mut Document, new_order: &[usize]) -> PdfResult<()> {
    let ids = page_ids(doc);
    if new_order.len() != ids.len() {
        return Err(PdfError::Other(format!(
            "New order has {} entries but document has {} pages",
            new_order.len(),
            ids.len()
        )));
    }
    let mut seen = vec![false; ids.len()];
    for &i in new_order {
        if i >= ids.len() {
            return Err(PdfError::InvalidPage(i, ids.len()));
        }
        if std::mem::replace(&mut seen[i], true) {
            return Err(PdfError::Other(format!("Page {i} appears more than once in new order")));
        }
    }
    let order: Vec<ObjectId> = new_order.iter().map(|&i| ids[i]).collect();
    flatten_page_tree(doc, &order)
}

pub fn insert_blank_page(doc: &mut Document, at_index: usize, width_pt: f32, height_pt: f32) -> PdfResult<()> {
    let mut ids = page_ids(doc);
    if at_index > ids.len() {
        return Err(PdfError::InvalidPage(at_index, ids.len()));
    }
    if !(width_pt > 0.0 && height_pt > 0.0) || !width_pt.is_finite() || !height_pt.is_finite() {
        return Err(PdfError::Other("Page dimensions must be positive".into()));
    }
    let root = root_pages_id(doc)?;
    let content = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
    let mut page = Dictionary::new();
    page.set("Type", name("Page"));
    page.set("Parent", Object::Reference(root));
    page.set("MediaBox", real_array(&[0.0, 0.0, width_pt, height_pt]));
    page.set("Resources", Object::Dictionary(Dictionary::new()));
    page.set("Contents", Object::Reference(content));
    let pid = doc.add_object(Object::Dictionary(page));
    ids.insert(at_index, pid);
    flatten_page_tree(doc, &ids)
}

pub fn crop_page(doc: &mut Document, page_index: usize, rect: PdfRect) -> PdfResult<()> {
    let rect = PdfRect::new(rect.x1, rect.y1, rect.x2, rect.y2);
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Err(PdfError::Other("Crop rectangle must have a positive area".into()));
    }
    let pid = page_id_at(doc, page_index)?;
    doc.get_dictionary_mut(pid)?.set("CropBox", rect_obj(&rect));
    Ok(())
}

fn ext_gstate(opacity: f32) -> Object {
    let o = opacity.clamp(0.0, 1.0);
    let mut gs = Dictionary::new();
    gs.set("Type", name("ExtGState"));
    gs.set("ca", o);
    gs.set("CA", o);
    Object::Dictionary(gs)
}

/// Stamp centered, rotated, semi-transparent Helvetica text on every page.
pub fn add_watermark(doc: &mut Document, opts: &WatermarkOptions) -> PdfResult<()> {
    if opts.text.is_empty() {
        return Err(PdfError::Other("Watermark text is empty".into()));
    }
    let size = if opts.font_size > 0.0 { opts.font_size } else { 48.0 };
    let font_id = doc.add_object(Object::Dictionary(helvetica_font_dict()));
    let gs_id = doc.add_object(ext_gstate(opts.opacity));
    let text_w = helvetica_text_width(&opts.text, size);
    let (sin, cos) = opts.rotation_deg.to_radians().sin_cos();
    let [r, g, b] = opts.color.map(|c| c.clamp(0.0, 1.0));
    for pid in page_ids(doc) {
        let (_, crop) = page_boxes(doc, pid);
        let font = add_page_resource(doc, pid, b"Font", "UbWmF", Object::Reference(font_id))?;
        let gs = add_page_resource(doc, pid, b"ExtGState", "UbWmGS", Object::Reference(gs_id))?;
        let cx = (crop.x1 + crop.x2) / 2.0;
        let cy = (crop.y1 + crop.y2) / 2.0;
        let content = format!(
            "q\n/{gs} gs\n{} {} {} rg\nBT\n/{font} {} Tf\n{} {} {} {} {} {} Tm\n{} {} Td\n{} Tj\nET\nQ\n",
            fmt_num(r),
            fmt_num(g),
            fmt_num(b),
            fmt_num(size),
            fmt_num(cos),
            fmt_num(sin),
            fmt_num(-sin),
            fmt_num(cos),
            fmt_num(cx),
            fmt_num(cy),
            fmt_num(-text_w / 2.0),
            fmt_num(-size * 0.35),
            pdf_literal(&opts.text),
        );
        wrap_and_append_content(doc, pid, content.into_bytes())?;
    }
    Ok(())
}

/// Format the Bates label for the n-th page (0-based offset).
pub fn bates_label(opts: &BatesOptions, offset: u64) -> String {
    let n = opts.start_number.saturating_add(offset);
    format!("{}{:0width$}{}", opts.prefix, n, opts.suffix, width = opts.digits)
}

/// Stamp sequential Bates numbers on every page.
pub fn add_bates_numbers(doc: &mut Document, opts: &BatesOptions) -> PdfResult<()> {
    let pos = opts.position.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    let (vert, horiz) = match pos.as_str() {
        "bottom-right" => ("bottom", "right"),
        "bottom-left" => ("bottom", "left"),
        "bottom-center" | "bottom-centre" | "bottom" => ("bottom", "center"),
        "top-right" => ("top", "right"),
        "top-left" => ("top", "left"),
        "top-center" | "top-centre" | "top" => ("top", "center"),
        other => return Err(PdfError::Other(format!("Unknown Bates position '{other}'"))),
    };
    let size = if opts.font_size > 0.0 { opts.font_size } else { 10.0 };
    let margin = 18.0;
    let font_id = doc.add_object(Object::Dictionary(helvetica_font_dict()));
    for (i, pid) in page_ids(doc).into_iter().enumerate() {
        let label = bates_label(opts, i as u64);
        let w = helvetica_text_width(&label, size);
        let (_, crop) = page_boxes(doc, pid);
        let x = match horiz {
            "left" => crop.x1 + margin,
            "right" => crop.x2 - margin - w,
            _ => (crop.x1 + crop.x2 - w) / 2.0,
        };
        let y = match vert {
            "top" => crop.y2 - margin - size * 0.75,
            _ => crop.y1 + margin,
        };
        let font = add_page_resource(doc, pid, b"Font", "UbBatesF", Object::Reference(font_id))?;
        let content = format!(
            "q\n0 g\nBT\n/{font} {} Tf\n1 0 0 1 {} {} Tm\n{} Tj\nET\nQ\n",
            fmt_num(size),
            fmt_num(x),
            fmt_num(y),
            pdf_literal(&label)
        );
        wrap_and_append_content(doc, pid, content.into_bytes())?;
    }
    Ok(())
}

/// Cover an existing text region with an opaque white box and draw replacement Helvetica text
/// (rudimentary in-place PDF text editing). Passing empty `new_text` erases the region.
pub fn replace_text_region(
    doc: &mut Document,
    page_index: usize,
    rect: PdfRect,
    new_text: &str,
    font_size: f32,
) -> PdfResult<()> {
    let pid = page_id_at(doc, page_index)?;
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size.clamp(6.0, 72.0)
    } else {
        (rect.height() * 0.85).clamp(6.0, 72.0)
    };
    let pad = 1.5_f32;
    let bx = rect.x1.min(rect.x2) - pad;
    let by = rect.y1.min(rect.y2) - pad;
    let bw = (rect.width() + pad * 2.0).max(4.0);
    let bh = (rect.height() + pad * 2.0).max(size + 2.0);

    let mut content = format!(
        "q\n1 1 1 rg\n{} {} {} {} re f\n",
        fmt_num(bx),
        fmt_num(by),
        fmt_num(bw),
        fmt_num(bh),
    );

    if !new_text.is_empty() {
        let font_id = doc.add_object(Object::Dictionary(helvetica_font_dict()));
        let font = add_page_resource(doc, pid, b"Font", "AdEditF", Object::Reference(font_id))?;
        let tx = rect.x1.min(rect.x2);
        let ty = rect.y1.min(rect.y2) + (rect.height() - size).max(0.0) * 0.25;
        content.push_str(&format!(
            "0.08 0.08 0.1 rg\nBT\n/{font} {} Tf\n1 0 0 1 {} {} Tm\n{} Tj\nET\n",
            fmt_num(size),
            fmt_num(tx),
            fmt_num(ty),
            pdf_literal(new_text),
        ));
    }

    content.push_str("Q\n");
    wrap_and_append_content(doc, pid, content.into_bytes())?;
    Ok(())
}

/// Unused-import guard for `StringFormat` (kept for helper symmetry).
#[allow(dead_code)]
pub(crate) fn hex_string(bytes: &[u8]) -> Object {
    Object::String(bytes.to_vec(), StringFormat::Hexadecimal)
}

// ---------------------------------------------------------------------------
// Test utilities (shared with other modules' tests)
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod test_util {
    use super::*;

    /// Build an in-memory document with one page per entry in `texts`, each
    /// drawing its text with Helvetica 12pt at (72, 720).
    pub(crate) fn make_doc(texts: &[&str]) -> Document {
        make_doc_sized(texts, 612.0, 792.0)
    }

    pub(crate) fn make_doc_sized(texts: &[&str], w: f32, h: f32) -> Document {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(Object::Dictionary(helvetica_font_dict()));
        let mut kids = Vec::new();
        for t in texts {
            let content = format!("BT\n/F1 12 Tf\n72 720 Td\n{} Tj\nET\n", pdf_literal(t));
            let cid = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
            let mut fonts = Dictionary::new();
            fonts.set("F1", Object::Reference(font_id));
            let mut res = Dictionary::new();
            res.set("Font", Object::Dictionary(fonts));
            let mut page = Dictionary::new();
            page.set("Type", name("Page"));
            page.set("Parent", Object::Reference(pages_id));
            page.set("Resources", Object::Dictionary(res));
            page.set("Contents", Object::Reference(cid));
            kids.push(Object::Reference(doc.add_object(Object::Dictionary(page))));
        }
        let mut pages = Dictionary::new();
        pages.set("Type", name("Pages"));
        pages.set("Count", kids.len() as i64);
        pages.set("Kids", Object::Array(kids));
        pages.set("MediaBox", real_array(&[0.0, 0.0, w, h]));
        doc.objects.insert(pages_id, Object::Dictionary(pages));
        let mut catalog = Dictionary::new();
        catalog.set("Type", name("Catalog"));
        catalog.set("Pages", Object::Reference(pages_id));
        let cat_id = doc.add_object(Object::Dictionary(catalog));
        doc.trailer.set("Root", Object::Reference(cat_id));
        doc
    }

    pub(crate) fn save(doc: &mut Document) -> Vec<u8> {
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        buf
    }

    pub(crate) fn roundtrip(doc: &mut Document) -> Document {
        Document::load_mem(&save(doc)).unwrap()
    }

    pub(crate) fn page_texts(doc: &Document) -> Vec<String> {
        (0..doc.get_pages().len()).map(|i| crate::text::extract_page_text(doc, i).unwrap()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;

    #[test]
    fn metadata_roundtrip() {
        let mut doc = make_doc(&["a"]);
        let meta = DocumentMetadata {
            title: Some("My Title".into()),
            author: Some("Ünïcode Author".into()),
            keywords: Some("x, y".into()),
            ..Default::default()
        };
        set_metadata(&mut doc, &meta).unwrap();
        let doc = roundtrip(&mut doc);
        let m = extract_metadata(&doc, 1234);
        assert_eq!(m.title.as_deref(), Some("My Title"));
        assert_eq!(m.author.as_deref(), Some("Ünïcode Author"));
        assert_eq!(m.keywords.as_deref(), Some("x, y"));
        assert_eq!(m.subject, None);
        assert_eq!(m.page_count, 1);
        assert_eq!(m.file_size_bytes, 1234);
    }

    #[test]
    fn page_infos_inherit_boxes_and_rotation() {
        let mut doc = make_doc_sized(&["a", "b"], 300.0, 400.0);
        let p1 = page_id_at(&doc, 1).unwrap();
        doc.get_dictionary_mut(p1).unwrap().set("CropBox", real_array(&[10.0, 10.0, 110.0, 210.0]));
        doc.get_dictionary_mut(p1).unwrap().set("Rotate", 90);
        let infos = list_page_infos(&doc);
        assert_eq!(infos.len(), 2);
        assert_eq!((infos[0].width_pt, infos[0].height_pt, infos[0].rotation), (300.0, 400.0, 0));
        assert_eq!((infos[1].width_pt, infos[1].height_pt, infos[1].rotation), (100.0, 200.0, 90));
    }

    #[test]
    fn rotate_and_crop() {
        let mut doc = make_doc(&["a"]);
        rotate_page(&mut doc, 0, 90).unwrap();
        rotate_page(&mut doc, 0, 270).unwrap();
        assert_eq!(list_page_infos(&doc)[0].rotation, 0);
        rotate_page(&mut doc, 0, -90).unwrap();
        assert_eq!(list_page_infos(&doc)[0].rotation, 270);
        assert!(rotate_page(&mut doc, 0, 45).is_err());
        assert!(rotate_page(&mut doc, 3, 90).is_err());
        crop_page(&mut doc, 0, PdfRect::new(50.0, 50.0, 250.0, 150.0)).unwrap();
        let info = &list_page_infos(&doc)[0];
        assert_eq!((info.width_pt, info.height_pt), (200.0, 100.0));
        assert!(crop_page(&mut doc, 0, PdfRect::new(5.0, 5.0, 5.0, 50.0)).is_err());
    }

    #[test]
    fn delete_reorder_insert() {
        let mut doc = make_doc(&["one", "two", "three", "four"]);
        reorder_pages(&mut doc, &[3, 2, 1, 0]).unwrap();
        let mut doc = roundtrip(&mut doc);
        let t = page_texts(&doc);
        assert!(t[0].contains("four") && t[3].contains("one"), "{t:?}");

        delete_pages(&mut doc, &[1, 2]).unwrap();
        let mut doc = roundtrip(&mut doc);
        let t = page_texts(&doc);
        assert_eq!(t.len(), 2);
        assert!(t[0].contains("four") && t[1].contains("one"), "{t:?}");

        insert_blank_page(&mut doc, 1, 200.0, 300.0).unwrap();
        let doc = roundtrip(&mut doc);
        let infos = list_page_infos(&doc);
        assert_eq!(infos.len(), 3);
        assert_eq!((infos[1].width_pt, infos[1].height_pt), (200.0, 300.0));
        assert_eq!(infos[0].width_pt, 612.0);
    }

    #[test]
    fn reorder_and_delete_validation() {
        let mut doc = make_doc(&["a", "b"]);
        assert!(reorder_pages(&mut doc, &[0]).is_err());
        assert!(reorder_pages(&mut doc, &[0, 0]).is_err());
        assert!(reorder_pages(&mut doc, &[0, 5]).is_err());
        assert!(delete_pages(&mut doc, &[0, 1]).is_err());
        assert!(delete_pages(&mut doc, &[7]).is_err());
        assert!(insert_blank_page(&mut doc, 9, 100.0, 100.0).is_err());
        assert!(insert_blank_page(&mut doc, 0, 0.0, 100.0).is_err());
    }

    #[test]
    fn merge_and_split() {
        let a = make_doc(&["alpha", "beta"]);
        let b = make_doc_sized(&["gamma"], 200.0, 200.0);
        let mut merged = merge_documents(&[a, b]).unwrap();
        let merged = roundtrip(&mut merged);
        let t = page_texts(&merged);
        assert_eq!(t.len(), 3);
        assert!(t[0].contains("alpha") && t[1].contains("beta") && t[2].contains("gamma"), "{t:?}");
        let infos = list_page_infos(&merged);
        assert_eq!(infos[2].width_pt, 200.0);
        assert_eq!(infos[0].width_pt, 612.0);

        let parts = split_document(&merged, &[(0, 0), (1, 2)]).unwrap();
        assert_eq!(parts.len(), 2);
        let mut p0 = parts[0].clone();
        let mut p1 = parts[1].clone();
        let p0 = roundtrip(&mut p0);
        let p1 = roundtrip(&mut p1);
        assert_eq!(page_texts(&p0).len(), 1);
        assert!(page_texts(&p0)[0].contains("alpha"));
        let t1 = page_texts(&p1);
        assert_eq!(t1.len(), 2);
        assert!(t1[1].contains("gamma"));
        assert!(split_document(&merged, &[(2, 1)]).is_err());
        assert!(split_document(&merged, &[(0, 3)]).is_err());
        assert!(merge_documents(&[]).is_err());
    }

    #[test]
    fn merge_preserves_and_renames_form_fields() {
        let mut a = make_doc(&["a"]);
        let mut b = make_doc(&["b"]);
        for d in [&mut a, &mut b] {
            let f = FormFieldInfo {
                name: "name".into(),
                kind: FormFieldKind::Text,
                page_index: 0,
                rect: PdfRect::new(100.0, 100.0, 300.0, 120.0),
                value: Some("v".into()),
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
            crate::forms::add_form_field(d, &f).unwrap();
        }
        let mut merged = merge_documents(&[a, b]).unwrap();
        let merged = roundtrip(&mut merged);
        let fields = crate::forms::extract_form_fields(&merged);
        let names: Vec<_> = fields.iter().map(|f| (f.name.as_str(), f.page_index)).collect();
        assert_eq!(names, vec![("name", 0), ("name_2", 1)]);
    }

    #[test]
    fn outline_extraction() {
        let mut doc = make_doc(&["a", "b", "c"]);
        let ids = page_ids(&doc);
        let outlines_id = doc.new_object_id();
        let child_id = doc.new_object_id();
        let i1 = doc.new_object_id();
        let i2 = doc.new_object_id();
        let mut child = Dictionary::new();
        child.set("Title", literal("Child"));
        child.set("Parent", Object::Reference(i1));
        child.set("Dest", Object::Array(vec![Object::Reference(ids[1]), name("Fit")]));
        doc.objects.insert(child_id, Object::Dictionary(child));
        let mut d1 = Dictionary::new();
        d1.set("Title", literal("Chapter 1"));
        d1.set("Parent", Object::Reference(outlines_id));
        d1.set("Next", Object::Reference(i2));
        d1.set("First", Object::Reference(child_id));
        d1.set("Last", Object::Reference(child_id));
        d1.set("Dest", Object::Array(vec![Object::Reference(ids[0]), name("Fit")]));
        doc.objects.insert(i1, Object::Dictionary(d1));
        let mut d2 = Dictionary::new();
        d2.set("Title", literal("Chapter 2"));
        d2.set("Parent", Object::Reference(outlines_id));
        d2.set("Prev", Object::Reference(i1));
        let mut action = Dictionary::new();
        action.set("S", name("GoTo"));
        action.set("D", Object::String(b"named2".to_vec(), StringFormat::Literal));
        d2.set("A", Object::Dictionary(action));
        doc.objects.insert(i2, Object::Dictionary(d2));
        let mut ol = Dictionary::new();
        ol.set("Type", name("Outlines"));
        ol.set("First", Object::Reference(i1));
        ol.set("Last", Object::Reference(i2));
        doc.objects.insert(outlines_id, Object::Dictionary(ol));
        let mut dests = Dictionary::new();
        dests.set(
            "Names",
            Object::Array(vec![
                Object::String(b"named2".to_vec(), StringFormat::Literal),
                Object::Array(vec![Object::Reference(ids[2]), name("Fit")]),
            ]),
        );
        let mut names = Dictionary::new();
        names.set("Dests", Object::Dictionary(dests));
        let cat = doc.catalog_mut().unwrap();
        cat.set("Outlines", Object::Reference(outlines_id));
        cat.set("Names", Object::Dictionary(names));

        let doc = roundtrip(&mut doc);
        let ol = extract_outline(&doc);
        assert_eq!(ol.len(), 2);
        assert_eq!(ol[0].title, "Chapter 1");
        assert_eq!(ol[0].page_index, Some(0));
        assert_eq!(ol[0].children.len(), 1);
        assert_eq!(ol[0].children[0].page_index, Some(1));
        assert_eq!(ol[1].title, "Chapter 2");
        assert_eq!(ol[1].page_index, Some(2));
    }

    #[test]
    fn watermark_and_bates() {
        let mut doc = make_doc(&["hello", "world"]);
        add_watermark(&mut doc, &WatermarkOptions::default()).unwrap();
        let opts = BatesOptions { prefix: "ABC-".into(), digits: 4, start_number: 7, ..Default::default() };
        add_bates_numbers(&mut doc, &opts).unwrap();
        let doc = roundtrip(&mut doc);
        let t = page_texts(&doc);
        assert!(t[0].contains("hello") && t[0].contains("CONFIDENTIAL") && t[0].contains("ABC-0007"), "{t:?}");
        assert!(t[1].contains("ABC-0008"), "{t:?}");
        let mut doc2 = make_doc(&["x"]);
        let bad = BatesOptions { position: "middle".into(), ..Default::default() };
        assert!(add_bates_numbers(&mut doc2, &bad).is_err());
        assert_eq!(bates_label(&BatesOptions::default(), 0), "DOC-000001");
    }

    #[test]
    fn helpers_behave() {
        assert_eq!(fmt_num(1.5), "1.5");
        assert_eq!(fmt_num(2.0), "2");
        assert_eq!(fmt_num(-0.0001), "0");
        assert_eq!(pdf_literal("a(b)\\"), "(a\\(b\\)\\\\)");
        assert_eq!(pdf_literal("é"), "(\\351)");
        assert!((helvetica_text_width("AB", 10.0) - 13.34).abs() < 0.01);
        let lines = wrap_text_lines("the quick brown fox jumps", 10.0, 60.0);
        assert!(lines.len() > 1);
    }
}
