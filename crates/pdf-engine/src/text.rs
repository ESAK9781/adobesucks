//! Text extraction & search.
//!
//! Primary extraction uses `lopdf::Document::extract_text`; a built-in content
//! stream interpreter (tracking the CTM, text matrices and font metrics) is
//! used as a fallback and to compute approximate match rectangles. The same
//! interpreter powers true content redaction in `annotations::apply_redactions`.

use crate::pages::{
    as_dict_any, dict_get, dict_get_array, dict_get_i64, dict_get_name, helvetica_code_width, num, page_id_at,
    resolve, MAX_DEPTH,
};
use crate::types::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId};
use std::collections::BTreeMap;

pub(crate) type Matrix = [f32; 6];
pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a × b` in PDF row-vector convention (apply `a`, then `b`).
pub(crate) fn mat_mul(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

pub(crate) fn transform_point(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Font metrics & decoding info needed for layout.
pub(crate) struct FontInfo<'a> {
    two_byte: bool,
    first_char: i64,
    widths: Vec<f32>,
    default_width: f32,
    helvetica_like: bool,
    encoding: Option<Encoding<'a>>,
}

impl<'a> FontInfo<'a> {
    fn new(doc: &'a Document, dict: &'a Dictionary) -> Self {
        let subtype = dict_get_name(doc, dict, b"Subtype").unwrap_or_default();
        let two_byte = subtype == b"Type0";
        let base = dict_get_name(doc, dict, b"BaseFont").unwrap_or_default();
        let base_s = String::from_utf8_lossy(&base).to_ascii_lowercase();
        let first_char = dict_get_i64(doc, dict, b"FirstChar").unwrap_or(0);
        let widths: Vec<f32> = dict_get_array(doc, dict, b"Widths")
            .map(|a| a.iter().map(|o| num(doc, o).unwrap_or(0.0)).collect())
            .unwrap_or_default();
        let default_width = if two_byte {
            // Approximate CID font widths with DW (default 1000) scaled to a typical glyph.
            dict_get_array(doc, dict, b"DescendantFonts")
                .and_then(|a| a.first())
                .and_then(|d| as_dict_any(resolve(doc, d)))
                .and_then(|d| dict_get(doc, d, b"DW"))
                .and_then(|o| num(doc, o))
                .unwrap_or(1000.0)
                .min(1000.0)
                * 0.5
        } else if base_s.contains("courier") {
            600.0
        } else {
            500.0
        };
        FontInfo {
            two_byte,
            first_char,
            widths,
            default_width,
            helvetica_like: base_s.contains("helvetica") || base_s.contains("arial") || base.is_empty(),
            encoding: dict.get_font_encoding(doc).ok(),
        }
    }

    fn fallback() -> FontInfo<'static> {
        FontInfo {
            two_byte: false,
            first_char: 0,
            widths: Vec::new(),
            default_width: 500.0,
            helvetica_like: true,
            encoding: None,
        }
    }

    /// Glyph width in 1/1000 text space units for a character code.
    pub(crate) fn code_width(&self, code: u32) -> f32 {
        if !self.widths.is_empty() {
            let idx = code as i64 - self.first_char;
            if idx >= 0 && (idx as usize) < self.widths.len() {
                let w = self.widths[idx as usize];
                if w > 0.0 {
                    return w;
                }
            }
        }
        if !self.two_byte && self.helvetica_like && code < 256 {
            return helvetica_code_width(code as u8);
        }
        self.default_width
    }

    /// Split a string into character codes (with byte length per code).
    pub(crate) fn codes(&self, bytes: &[u8]) -> Vec<(u32, usize)> {
        if self.two_byte {
            bytes
                .chunks(2)
                .map(|c| (if c.len() == 2 { u32::from(c[0]) << 8 | u32::from(c[1]) } else { u32::from(c[0]) }, c.len()))
                .collect()
        } else {
            bytes.iter().map(|&b| (u32::from(b), 1)).collect()
        }
    }

    pub(crate) fn decode(&self, bytes: &[u8]) -> String {
        if let Some(enc) = &self.encoding {
            if let Ok(s) = Document::decode_text(enc, bytes) {
                return s;
            }
        }
        if bytes.starts_with(&[0xFE, 0xFF]) {
            let units: Vec<u16> = bytes[2..].chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            return String::from_utf16_lossy(&units);
        }
        bytes.iter().map(|&b| b as char).collect()
    }
}

/// Mutable text/graphics state of the interpreter.
#[derive(Clone)]
pub(crate) struct TextState {
    pub ctm: Matrix,
    pub tm: Matrix,
    pub tlm: Matrix,
    pub font: Vec<u8>,
    pub size: f32,
    pub char_spacing: f32,
    pub word_spacing: f32,
    pub h_scale: f32,
    pub leading: f32,
    pub rise: f32,
}

impl Default for TextState {
    fn default() -> Self {
        TextState {
            ctm: IDENTITY,
            tm: IDENTITY,
            tlm: IDENTITY,
            font: Vec::new(),
            size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            h_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
        }
    }
}

/// One glyph produced by a text-showing operator.
#[derive(Clone, Debug)]
pub(crate) struct Glyph {
    /// Approximate bounding box in default user space.
    pub rect: PdfRect,
}

/// A text-showing operation with decoded text and per-glyph geometry.
#[derive(Clone, Debug)]
pub(crate) struct TextRun {
    pub text: String,
    pub glyphs: Vec<Glyph>,
    pub rect: Option<PdfRect>,
}

fn operand_num(op: &Operation, i: usize) -> Option<f32> {
    op.operands.get(i).and_then(|o| o.as_float().ok())
}

/// Font dictionaries available on a page (keyed by resource name).
pub(crate) fn page_fonts(doc: &Document, page_id: ObjectId) -> BTreeMap<Vec<u8>, &Dictionary> {
    doc.get_page_fonts(page_id).unwrap_or_default()
}

/// Decode a page's (concatenated) content stream into operations.
pub(crate) fn page_operations(doc: &Document, page_id: ObjectId) -> Option<Vec<Operation>> {
    let content = doc.get_page_content(page_id);
    Content::decode(&content).ok().map(|c| c.operations)
}

/// Interpret text operators and return all text runs, in content order.
pub(crate) fn text_runs(doc: &Document, page_id: ObjectId, ops: &[Operation]) -> Vec<TextRun> {
    let fonts_raw = page_fonts(doc, page_id);
    let fonts: BTreeMap<Vec<u8>, FontInfo<'_>> = fonts_raw.iter().map(|(k, d)| (k.clone(), FontInfo::new(doc, d))).collect();
    let fallback = FontInfo::fallback();
    let mut st = TextState::default();
    let mut stack: Vec<TextState> = Vec::new();
    let mut runs = Vec::new();

    for op in ops {
        match op.operator.as_str() {
            "q" => {
                if stack.len() < 256 {
                    stack.push(st.clone());
                }
            }
            "Q" => {
                if let Some(s) = stack.pop() {
                    st = s;
                }
            }
            "cm" => {
                let v: Vec<f32> = (0..6).filter_map(|i| operand_num(op, i)).collect();
                if v.len() == 6 {
                    st.ctm = mat_mul(&[v[0], v[1], v[2], v[3], v[4], v[5]], &st.ctm);
                }
            }
            "BT" => {
                st.tm = IDENTITY;
                st.tlm = IDENTITY;
            }
            "Tf" => {
                if let Some(Object::Name(n)) = op.operands.first() {
                    st.font = n.clone();
                }
                st.size = operand_num(op, 1).unwrap_or(st.size);
            }
            "Tc" => st.char_spacing = operand_num(op, 0).unwrap_or(0.0),
            "Tw" => st.word_spacing = operand_num(op, 0).unwrap_or(0.0),
            "Tz" => st.h_scale = operand_num(op, 0).unwrap_or(100.0) / 100.0,
            "TL" => st.leading = operand_num(op, 0).unwrap_or(0.0),
            "Ts" => st.rise = operand_num(op, 0).unwrap_or(0.0),
            "Td" | "TD" => {
                let (tx, ty) = (operand_num(op, 0).unwrap_or(0.0), operand_num(op, 1).unwrap_or(0.0));
                if op.operator == "TD" {
                    st.leading = -ty;
                }
                st.tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, tx, ty], &st.tlm);
                st.tm = st.tlm;
            }
            "Tm" => {
                let v: Vec<f32> = (0..6).filter_map(|i| operand_num(op, i)).collect();
                if v.len() == 6 {
                    st.tlm = [v[0], v[1], v[2], v[3], v[4], v[5]];
                    st.tm = st.tlm;
                }
            }
            "T*" => next_line(&mut st),
            "Tj" | "'" | "\"" | "TJ" => {
                if op.operator == "'" {
                    next_line(&mut st);
                }
                if op.operator == "\"" {
                    st.word_spacing = operand_num(op, 0).unwrap_or(st.word_spacing);
                    st.char_spacing = operand_num(op, 1).unwrap_or(st.char_spacing);
                    next_line(&mut st);
                }
                let font = fonts.get(&st.font).unwrap_or(&fallback);
                let elems: Vec<(usize, &Object)> = match op.operator.as_str() {
                    "TJ" => match op.operands.first() {
                        Some(Object::Array(a)) => a.iter().enumerate().collect(),
                        _ => Vec::new(),
                    },
                    "\"" => op.operands.get(2).map(|o| vec![(0, o)]).unwrap_or_default(),
                    _ => op.operands.first().map(|o| vec![(0, o)]).unwrap_or_default(),
                };
                let mut run = TextRun { text: String::new(), glyphs: Vec::new(), rect: None };
                for (_elem, o) in elems {
                    match o {
                        Object::String(bytes, _) => {
                            run.text.push_str(&font.decode(bytes));
                            for (code, len) in font.codes(bytes) {
                                let w = font.code_width(code) / 1000.0 * st.size;
                                let ws = if len == 1 && code == 32 { st.word_spacing } else { 0.0 };
                                let adv = (w + st.char_spacing + ws) * st.h_scale;
                                let trm = mat_mul(&st.tm, &st.ctm);
                                let (asc, desc) = (st.size * 0.8 + st.rise, -st.size * 0.22 + st.rise);
                                let w_box = w * st.h_scale;
                                let corners = [
                                    transform_point(&trm, 0.0, desc),
                                    transform_point(&trm, w_box, desc),
                                    transform_point(&trm, 0.0, asc),
                                    transform_point(&trm, w_box, asc),
                                ];
                                let rect = bbox(&corners);
                                run.glyphs.push(Glyph { rect });
                                st.tm = mat_mul(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], &st.tm);
                            }
                        }
                        o => {
                            if let Ok(n) = o.as_float() {
                                let adv = -n / 1000.0 * st.size * st.h_scale;
                                st.tm = mat_mul(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], &st.tm);
                                if n < -200.0 {
                                    run.text.push(' ');
                                }
                            }
                        }
                    }
                }
                run.rect = run.glyphs.iter().map(|g| g.rect).reduce(|a, b| union(&a, &b));
                runs.push(run);
            }
            _ => {}
        }
    }
    runs
}

fn next_line(st: &mut TextState) {
    st.tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.leading], &st.tlm);
    st.tm = st.tlm;
}

fn bbox(pts: &[(f32, f32)]) -> PdfRect {
    let (mut x1, mut y1, mut x2, mut y2) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in pts {
        x1 = x1.min(x);
        y1 = y1.min(y);
        x2 = x2.max(x);
        y2 = y2.max(y);
    }
    PdfRect { x1, y1, x2, y2 }
}

pub(crate) fn union(a: &PdfRect, b: &PdfRect) -> PdfRect {
    PdfRect { x1: a.x1.min(b.x1), y1: a.y1.min(b.y1), x2: a.x2.max(b.x2), y2: a.y2.max(b.y2) }
}

/// Build page text from runs, inserting line breaks and spaces from geometry.
fn runs_to_text(runs: &[TextRun]) -> String {
    let mut out = String::new();
    let mut last: Option<PdfRect> = None;
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        if let (Some(prev), Some(cur)) = (last, run.rect) {
            let h = (cur.y2 - cur.y1).abs().max(1.0);
            let same_line = (cur.y1 - prev.y1).abs() < h * 0.5;
            if !same_line {
                out.push('\n');
            } else if cur.x1 - prev.x2 > h * 0.15 && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out.push_str(&run.text);
        if run.rect.is_some() {
            last = run.rect;
        }
    }
    out
}

fn fallback_page_text(doc: &Document, page_id: ObjectId) -> String {
    let Some(ops) = page_operations(doc, page_id) else { return String::new() };
    runs_to_text(&text_runs(doc, page_id, &ops))
}

pub fn extract_page_text(doc: &Document, page_index: usize) -> PdfResult<String> {
    let page_id = page_id_at(doc, page_index)?;
    let primary = doc.extract_text(&[(page_index + 1) as u32]).unwrap_or_default();
    if !primary.trim().is_empty() {
        return Ok(primary);
    }
    Ok(fallback_page_text(doc, page_id))
}

fn fold(c: char, case_sensitive: bool) -> char {
    if case_sensitive { c } else { c.to_lowercase().next().unwrap_or(c) }
}

fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == *needle {
            out.push(i);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Rectangles of occurrences found within individual text runs (in order).
fn run_match_rects(runs: &[TextRun], needle: &[char], case_sensitive: bool) -> Vec<PdfRect> {
    let mut rects = Vec::new();
    for run in runs {
        let chars: Vec<char> = run.text.chars().map(|c| fold(c, case_sensitive)).collect();
        for start in find_all(&chars, needle) {
            // Map decoded chars to glyphs 1:1 when counts agree, else use the run box.
            let r = if chars.len() == run.glyphs.len() {
                run.glyphs[start..start + needle.len()].iter().map(|g| g.rect).reduce(|a, b| union(&a, &b))
            } else {
                run.rect
            };
            if let Some(r) = r {
                rects.push(r);
            }
        }
    }
    rects
}

/// Bounding boxes of the words on a page (user space), for snapping selection-style
/// annotations to text. Falls back to whole text runs when glyph geometry is unavailable.
pub fn page_word_rects(doc: &Document, page_index: usize) -> Vec<PdfRect> {
    let Some(page_id) = doc.get_pages().values().copied().nth(page_index) else {
        return Vec::new();
    };
    let Some(ops) = page_operations(doc, page_id) else { return Vec::new() };
    let mut out = Vec::new();
    for run in text_runs(doc, page_id, &ops) {
        let chars: Vec<char> = run.text.chars().collect();
        if chars.len() == run.glyphs.len() && !chars.is_empty() {
            let mut cur: Option<PdfRect> = None;
            for (c, g) in chars.iter().zip(&run.glyphs) {
                if c.is_whitespace() {
                    out.extend(cur.take());
                } else {
                    cur = Some(match cur {
                        Some(r) => union(&r, &g.rect),
                        None => g.rect,
                    });
                }
            }
            out.extend(cur);
        } else if let Some(r) = run.rect {
            out.push(r);
        }
    }
    out
}

pub fn search_text(doc: &Document, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
    let needle: Vec<char> = query.chars().map(|c| fold(c, case_sensitive)).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let page_ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for (page_index, &page_id) in page_ids.iter().enumerate().take(100_000) {
        let Ok(text) = extract_page_text(doc, page_index) else { continue };
        let raw: Vec<char> = text.chars().collect();
        let hay: Vec<char> = raw.iter().map(|&c| fold(c, case_sensitive)).collect();
        let hits = find_all(&hay, &needle);
        if hits.is_empty() {
            continue;
        }
        let rects = page_operations(doc, page_id)
            .map(|ops| run_match_rects(&text_runs(doc, page_id, &ops), &needle, case_sensitive))
            .unwrap_or_default();
        for (k, start) in hits.into_iter().enumerate() {
            let s = start.saturating_sub(40);
            let e = (start + needle.len() + 40).min(raw.len());
            let snippet: String = raw[s..e].iter().map(|&c| if c.is_control() { ' ' } else { c }).collect();
            out.push(SearchMatch {
                page_index,
                char_offset: start,
                length: needle.len(),
                snippet: snippet.trim().to_string(),
                rect: rects.get(k).copied(),
            });
        }
    }
    let _ = MAX_DEPTH;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::test_util::*;
    use crate::pages::{helvetica_font_dict, name};
    use lopdf::{Dictionary, Stream};

    #[test]
    fn extracts_text_per_page() {
        let mut doc = make_doc(&["Hello World", "Second page"]);
        let doc = roundtrip(&mut doc);
        assert!(extract_page_text(&doc, 0).unwrap().contains("Hello World"));
        assert!(extract_page_text(&doc, 1).unwrap().contains("Second page"));
        assert!(matches!(extract_page_text(&doc, 2), Err(PdfError::InvalidPage(2, 2))));
    }

    #[test]
    fn fallback_parser_handles_tj_arrays_and_positions() {
        let mut doc = make_doc(&["x"]);
        let pid = crate::pages::page_id_at(&doc, 0).unwrap();
        let content = b"q 2 0 0 2 0 0 cm BT /F1 10 Tf 10 20 Td [(Hel) -50 (lo)] TJ 0 -12 Td (World) Tj ET Q".to_vec();
        let cid = doc.add_object(Stream::new(Dictionary::new(), content));
        doc.get_dictionary_mut(pid).unwrap().set("Contents", Object::Reference(cid));
        let ops = page_operations(&doc, pid).unwrap();
        let runs = text_runs(&doc, pid, &ops);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "Hello");
        let r = runs[0].rect.unwrap();
        // origin (10,20) scaled by 2 => (20,40)
        assert!((r.x1 - 20.0).abs() < 0.01, "{r:?}");
        assert!(r.y1 < 40.0 && r.y2 > 40.0);
        let text = fallback_page_text(&doc, pid);
        assert!(text.contains("Hello") && text.contains("World"), "{text}");
        assert!(text.contains('\n'));
    }

    #[test]
    fn search_finds_matches_with_rects_and_snippets() {
        let mut doc = make_doc(&["The quick brown fox", "Another FOX here fox"]);
        let doc = roundtrip(&mut doc);
        let hits = search_text(&doc, "fox", false);
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert_eq!(hits[0].page_index, 0);
        assert_eq!(hits[1].page_index, 1);
        assert!(hits[0].snippet.contains("quick brown fox"));
        let r = hits[0].rect.expect("rect");
        // "The quick brown " at 12pt Helvetica starts the match at x ≈ 72 + width
        let expected_x = 72.0 + crate::pages::helvetica_text_width("The quick brown ", 12.0);
        assert!((r.x1 - expected_x).abs() < 0.5, "{r:?} vs {expected_x}");
        assert!(r.y1 < 720.0 && r.y2 > 720.0);
        let cs = search_text(&doc, "FOX", true);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].page_index, 1);
        assert!(search_text(&doc, "", false).is_empty());
    }

    #[test]
    fn handles_page_without_fonts() {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let cid = doc.add_object(Stream::new(Dictionary::new(), b"BT 12 TL (abc) ' ET".to_vec()));
        let mut page = Dictionary::new();
        page.set("Type", name("Page"));
        page.set("Parent", Object::Reference(pages_id));
        page.set("Contents", Object::Reference(cid));
        let page_id = doc.add_object(Object::Dictionary(page));
        let mut pages = Dictionary::new();
        pages.set("Type", name("Pages"));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", 1);
        doc.objects.insert(pages_id, Object::Dictionary(pages));
        let mut cat = Dictionary::new();
        cat.set("Type", name("Catalog"));
        cat.set("Pages", Object::Reference(pages_id));
        let cat_id = doc.add_object(Object::Dictionary(cat));
        doc.trailer.set("Root", Object::Reference(cat_id));
        let _ = helvetica_font_dict();
        assert!(extract_page_text(&doc, 0).unwrap().contains("abc"));
    }

    #[test]
    fn matrix_math() {
        let m = mat_mul(&[1.0, 0.0, 0.0, 1.0, 5.0, 5.0], &[2.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
        assert_eq!(transform_point(&m, 1.0, 1.0), (12.0, 12.0));
    }
}
