//! Text extraction & search.
//!
//! Primary extraction uses `lopdf::Document::extract_text`; a built-in content
//! stream interpreter (tracking the CTM, text matrices, font metrics and Form
//! XObjects) is used as a fallback and to compute exact per-glyph boxes for
//! search highlights and text selection (`textsel`). The same interpreter powers
//! true content redaction in `annotations::apply_redactions`.

use crate::fontmetrics::StdFont;
use crate::pages::{
    as_dict_any, dict_get, dict_get_array, dict_get_dict, dict_get_i64, dict_get_name, num, page_id_at, resolve,
    MAX_DEPTH,
};
use crate::types::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId};
use std::collections::BTreeMap;

pub(crate) type Matrix = [f32; 6];
pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// Form XObject nesting limit.
const MAX_FORM_DEPTH: usize = 8;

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

fn matrix_of(doc: &Document, arr: &[Object]) -> Option<Matrix> {
    if arr.len() < 6 {
        return None;
    }
    let v: Vec<f32> = arr.iter().take(6).filter_map(|o| num(doc, o)).collect();
    (v.len() == 6).then(|| [v[0], v[1], v[2], v[3], v[4], v[5]])
}

/// Font metrics & decoding info needed for layout.
pub(crate) struct FontInfo<'a> {
    two_byte: bool,
    first_char: i64,
    widths: Vec<f32>,
    missing_width: Option<f32>,
    /// Width for codes with no other information (1/1000 em).
    default_width: f32,
    /// CID widths from a CIDFont `/W` array (single entries and ranges).
    cid_widths: BTreeMap<u32, f32>,
    cid_ranges: Vec<(u32, u32, f32)>,
    std_font: Option<StdFont>,
    /// Glyph-space → text-space scale × 1000 (1.0 for ordinary fonts, `FontMatrix[0]*1000` for Type3).
    width_scale: f32,
    /// Glyph box extent in em above / below the baseline.
    ascent: f32,
    descent: f32,
    encoding: Option<Encoding<'a>>,
}

const DEFAULT_ASCENT: f32 = 0.8;
const DEFAULT_DESCENT: f32 = -0.2;

impl<'a> FontInfo<'a> {
    fn new(doc: &'a Document, dict: &'a Dictionary) -> Self {
        let subtype = dict_get_name(doc, dict, b"Subtype").unwrap_or_default();
        let two_byte = subtype == b"Type0";
        let is_type3 = subtype == b"Type3";
        let base = dict_get_name(doc, dict, b"BaseFont").unwrap_or_default();
        let base_s = String::from_utf8_lossy(&base).to_string();
        let first_char = dict_get_i64(doc, dict, b"FirstChar").unwrap_or(0);
        let widths: Vec<f32> = dict_get_array(doc, dict, b"Widths")
            .map(|a| a.iter().map(|o| num(doc, o).unwrap_or(0.0)).collect())
            .unwrap_or_default();

        let descendant = if two_byte {
            dict_get_array(doc, dict, b"DescendantFonts")
                .and_then(|a| a.first())
                .and_then(|d| as_dict_any(resolve(doc, d)))
        } else {
            None
        };
        let metrics_dict = descendant.unwrap_or(dict);
        let descriptor = dict_get_dict(doc, metrics_dict, b"FontDescriptor");
        let missing_width = descriptor.and_then(|d| dict_get(doc, d, b"MissingWidth")).and_then(|o| num(doc, o));

        let mut cid_widths = BTreeMap::new();
        let mut cid_ranges = Vec::new();
        let mut default_width = 500.0;
        if let Some(cf) = descendant {
            default_width = dict_get(doc, cf, b"DW").and_then(|o| num(doc, o)).unwrap_or(1000.0);
            if let Some(w) = dict_get_array(doc, cf, b"W") {
                let mut i = 0;
                while i + 1 < w.len() {
                    let Some(c) = num(doc, &w[i]) else { break };
                    let c = c.max(0.0) as u32;
                    match resolve(doc, &w[i + 1]) {
                        Object::Array(a) => {
                            for (k, x) in a.iter().enumerate() {
                                if let Some(x) = num(doc, x) {
                                    cid_widths.insert(c + k as u32, x);
                                }
                            }
                            i += 2;
                        }
                        other => {
                            let c2 = num(doc, other).unwrap_or(c as f32).max(0.0) as u32;
                            let x = w.get(i + 2).and_then(|o| num(doc, o)).unwrap_or(default_width);
                            cid_ranges.push((c, c2, x));
                            i += 3;
                        }
                    }
                }
            }
        } else if base_s.to_ascii_lowercase().contains("courier") {
            default_width = 600.0;
        }

        let std_font = if two_byte || is_type3 {
            None
        } else if base.is_empty() {
            Some(StdFont::Helvetica)
        } else {
            StdFont::from_base_font(&base_s)
        };

        let mut width_scale = 1.0;
        let (mut ascent, mut descent) = (DEFAULT_ASCENT, DEFAULT_DESCENT);
        if is_type3 {
            let fm = dict_get_array(doc, dict, b"FontMatrix").and_then(|a| matrix_of(doc, a)).unwrap_or([0.001, 0.0, 0.0, 0.001, 0.0, 0.0]);
            width_scale = fm[0] * 1000.0;
            if let Some(bb) = dict_get_array(doc, dict, b"FontBBox") {
                let v: Vec<f32> = bb.iter().filter_map(|o| num(doc, o)).collect();
                if v.len() == 4 && fm[3] > 0.0 {
                    let (d, a) = (v[1].min(v[3]) * fm[3], v[1].max(v[3]) * fm[3]);
                    if a > 0.1 && a < 2.0 && d <= 0.0 && d > -1.0 {
                        ascent = a;
                        descent = d;
                    }
                }
            }
        } else if let Some(d) = descriptor {
            let asc = dict_get(doc, d, b"Ascent").and_then(|o| num(doc, o)).map(|v| v / 1000.0);
            let desc = dict_get(doc, d, b"Descent").and_then(|o| num(doc, o)).map(|v| v / 1000.0);
            if let Some(a) = asc.filter(|a| (0.4..=1.3).contains(a)) {
                ascent = a;
            }
            if let Some(dsc) = desc.map(|v| if v > 0.0 { -v } else { v }).filter(|v| (-0.6..=0.0).contains(v)) {
                descent = dsc;
            }
        }

        FontInfo {
            two_byte,
            first_char,
            widths,
            missing_width,
            default_width,
            cid_widths,
            cid_ranges,
            std_font,
            width_scale,
            ascent,
            descent,
            encoding: dict.get_font_encoding(doc).ok(),
        }
    }

    fn fallback() -> FontInfo<'static> {
        FontInfo {
            two_byte: false,
            first_char: 0,
            widths: Vec::new(),
            missing_width: None,
            default_width: 500.0,
            cid_widths: BTreeMap::new(),
            cid_ranges: Vec::new(),
            std_font: Some(StdFont::Helvetica),
            width_scale: 1.0,
            ascent: DEFAULT_ASCENT,
            descent: DEFAULT_DESCENT,
            encoding: None,
        }
    }

    /// Glyph advance in 1/1000 text-space units for a character code.
    pub(crate) fn code_width(&self, code: u32) -> f32 {
        if self.two_byte {
            if let Some(w) = self.cid_widths.get(&code) {
                return *w;
            }
            if let Some((_, _, w)) = self.cid_ranges.iter().find(|(a, b, _)| code >= *a && code <= *b) {
                return *w;
            }
            return self.default_width;
        }
        let idx = code as i64 - self.first_char;
        if idx >= 0 && (idx as usize) < self.widths.len() {
            return self.widths[idx as usize] * self.width_scale;
        }
        if !self.widths.is_empty() {
            // Outside the /Widths range the spec says use /MissingWidth (default 0).
            if let Some(mw) = self.missing_width {
                return mw * self.width_scale;
            }
            if self.std_font.is_none() {
                return self.default_width;
            }
        }
        if let Some(mw) = self.missing_width.filter(|w| *w > 0.0) {
            return mw * self.width_scale;
        }
        match self.std_font {
            Some(f) => f.width(code),
            None => self.default_width,
        }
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
        if let Some(enc) = &self.encoding
            && let Ok(s) = Document::decode_text(enc, bytes)
        {
            return s;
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
    /// Bounding box in default user space.
    pub rect: PdfRect,
    /// Exact glyph cell in user space: bottom-left, bottom-right, top-right, top-left
    /// (rotation / skew aware).
    pub quad: [(f32, f32); 4],
    /// Decoded Unicode text of the glyph (usually one char; empty when undecodable).
    pub text: String,
}

/// A text-showing operation with decoded text and per-glyph geometry.
#[derive(Clone, Debug)]
pub(crate) struct TextRun {
    pub text: String,
    pub glyphs: Vec<Glyph>,
    /// For each char of `text`, the glyph it came from (`None` for spaces synthesised from
    /// large TJ kerns).
    pub char_glyph: Vec<Option<usize>>,
    pub rect: Option<PdfRect>,
}

fn operand_num(op: &Operation, i: usize) -> Option<f32> {
    op.operands.get(i).and_then(|o| o.as_float().ok())
}

/// The page's resource dictionary (inherited through `/Parent`).
fn page_resources(doc: &Document, page_id: ObjectId) -> Option<&Dictionary> {
    let mut cur = doc.get_dictionary(page_id).ok()?;
    for _ in 0..MAX_DEPTH {
        if let Some(r) = dict_get_dict(doc, cur, b"Resources") {
            return Some(r);
        }
        cur = dict_get_dict(doc, cur, b"Parent")?;
    }
    None
}

/// Decode a page's (concatenated) content stream into operations.
pub(crate) fn page_operations(doc: &Document, page_id: ObjectId) -> Option<Vec<Operation>> {
    let content = doc.get_page_content(page_id);
    Content::decode(&content).ok().map(|c| c.operations)
}

/// Interpret text operators and return all text runs, in content order.
pub(crate) fn text_runs(doc: &Document, page_id: ObjectId, ops: &[Operation]) -> Vec<TextRun> {
    let mut st = TextState::default();
    let mut runs = Vec::new();
    interpret(doc, ops, page_resources(doc, page_id), &mut st, &mut runs, 0);
    runs
}

fn interpret<'a>(
    doc: &'a Document,
    ops: &[Operation],
    res: Option<&'a Dictionary>,
    st: &mut TextState,
    runs: &mut Vec<TextRun>,
    depth: usize,
) {
    let mut fonts: BTreeMap<Vec<u8>, FontInfo<'a>> = BTreeMap::new();
    if let Some(fd) = res.and_then(|r| dict_get_dict(doc, r, b"Font")) {
        for (k, v) in fd.iter() {
            if let Some(d) = as_dict_any(resolve(doc, v)) {
                fonts.insert(k.clone(), FontInfo::new(doc, d));
            }
        }
    }
    let xobjects = res.and_then(|r| dict_get_dict(doc, r, b"XObject"));
    let fallback = FontInfo::fallback();
    let mut stack: Vec<TextState> = Vec::new();

    for op in ops {
        match op.operator.as_str() {
            "q" => {
                if stack.len() < 256 {
                    stack.push(st.clone());
                }
            }
            "Q" => {
                if let Some(s) = stack.pop() {
                    *st = s;
                }
            }
            "cm" => {
                let v: Vec<f32> = (0..6).filter_map(|i| operand_num(op, i)).collect();
                if v.len() == 6 {
                    st.ctm = mat_mul(&[v[0], v[1], v[2], v[3], v[4], v[5]], &st.ctm);
                }
            }
            "Do" => {
                if depth >= MAX_FORM_DEPTH {
                    continue;
                }
                let Some(Object::Name(n)) = op.operands.first() else { continue };
                let Some(Object::Stream(s)) = xobjects.and_then(|x| dict_get(doc, x, n)) else { continue };
                if dict_get_name(doc, &s.dict, b"Subtype").as_deref() != Some(b"Form") {
                    continue;
                }
                let bytes = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                let Ok(content) = Content::decode(&bytes) else { continue };
                let fm = dict_get_array(doc, &s.dict, b"Matrix").and_then(|a| matrix_of(doc, a)).unwrap_or(IDENTITY);
                let form_res = dict_get_dict(doc, &s.dict, b"Resources").or(res);
                let saved = st.clone();
                st.ctm = mat_mul(&fm, &st.ctm);
                interpret(doc, &content.operations, form_res, st, runs, depth + 1);
                *st = saved;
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
            "T*" => next_line(st),
            "Tj" | "'" | "\"" | "TJ" => {
                if op.operator == "'" {
                    next_line(st);
                }
                if op.operator == "\"" {
                    st.word_spacing = operand_num(op, 0).unwrap_or(st.word_spacing);
                    st.char_spacing = operand_num(op, 1).unwrap_or(st.char_spacing);
                    next_line(st);
                }
                let font = fonts.get(&st.font).unwrap_or(&fallback);
                let elems: Vec<&Object> = match op.operator.as_str() {
                    "TJ" => match op.operands.first() {
                        Some(Object::Array(a)) => a.iter().collect(),
                        _ => Vec::new(),
                    },
                    "\"" => op.operands.get(2).into_iter().collect(),
                    _ => op.operands.first().into_iter().collect(),
                };
                let mut run = TextRun { text: String::new(), glyphs: Vec::new(), char_glyph: Vec::new(), rect: None };
                for o in elems {
                    match o {
                        Object::String(bytes, _) => show_string(font, st, bytes, &mut run),
                        o => {
                            if let Ok(n) = o.as_float() {
                                let adv = -n / 1000.0 * st.size * st.h_scale;
                                st.tm = mat_mul(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], &st.tm);
                                if n < -200.0 {
                                    run.text.push(' ');
                                    run.char_glyph.push(None);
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
}

fn show_string(font: &FontInfo<'_>, st: &mut TextState, bytes: &[u8], run: &mut TextRun) {
    let mut off = 0;
    for (code, len) in font.codes(bytes) {
        let slice = &bytes[off..(off + len).min(bytes.len())];
        off += len;
        let w = font.code_width(code) / 1000.0 * st.size;
        let ws = if len == 1 && code == 32 { st.word_spacing } else { 0.0 };
        let adv = (w + st.char_spacing + ws) * st.h_scale;
        let trm = mat_mul(&st.tm, &st.ctm);
        let (asc, desc) = (font.ascent * st.size + st.rise, font.descent * st.size + st.rise);
        let w_box = w * st.h_scale;
        let quad = [
            transform_point(&trm, 0.0, desc),
            transform_point(&trm, w_box, desc),
            transform_point(&trm, w_box, asc),
            transform_point(&trm, 0.0, asc),
        ];
        let rect = bbox(&quad);
        let text = font.decode(slice);
        let gi = run.glyphs.len();
        for c in text.chars() {
            run.text.push(c);
            run.char_glyph.push(Some(gi));
        }
        run.glyphs.push(Glyph { rect, quad, text });
        st.tm = mat_mul(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], &st.tm);
    }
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

/// Union of the glyph boxes covering chars `[start, start+len)` of a run's text.
fn run_char_span_rect(run: &TextRun, start: usize, len: usize) -> Option<PdfRect> {
    run.char_glyph
        .get(start..(start + len).min(run.char_glyph.len()))
        .into_iter()
        .flatten()
        .filter_map(|g| g.and_then(|i| run.glyphs.get(i)))
        .map(|g| g.rect)
        .reduce(|a, b| union(&a, &b))
        .or(run.rect)
}

/// Rectangles of occurrences found within individual text runs (in order).
fn run_match_rects(runs: &[TextRun], needle: &[char], case_sensitive: bool) -> Vec<PdfRect> {
    let mut rects = Vec::new();
    for run in runs {
        let chars: Vec<char> = run.text.chars().map(|c| fold(c, case_sensitive)).collect();
        for start in find_all(&chars, needle) {
            if let Some(r) = run_char_span_rect(run, start, needle.len()) {
                rects.push(r);
            }
        }
    }
    rects
}

/// Bounding boxes of the words on a page (user space). Words never span text runs;
/// falls back to the whole run when glyph geometry is unavailable.
pub fn page_word_rects(doc: &Document, page_index: usize) -> Vec<PdfRect> {
    let Some(page_id) = doc.get_pages().values().copied().nth(page_index) else {
        return Vec::new();
    };
    let Some(ops) = page_operations(doc, page_id) else { return Vec::new() };
    let mut out = Vec::new();
    for run in text_runs(doc, page_id, &ops) {
        let mut cur: Option<PdfRect> = None;
        for g in &run.glyphs {
            if g.text.chars().all(char::is_whitespace) && !g.text.is_empty() {
                out.extend(cur.take());
            } else {
                cur = Some(match cur {
                    Some(r) => union(&r, &g.rect),
                    None => g.rect,
                });
            }
        }
        out.extend(cur);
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
