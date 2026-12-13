//! Acrobat-style text selection geometry: per-character cells in reading (content) order,
//! caret hit-testing, word / line expansion and per-line selection quads.

use crate::text::{page_operations, text_runs};
use crate::types::PdfRect;
use lopdf::Document;

/// Cell frame: `(origin, unit u axis, unit v axis, width, height)`.
type Frame = ((f32, f32), (f32, f32), (f32, f32), f32, f32);

/// One selectable character cell.
#[derive(Clone, Debug)]
pub struct PageChar {
    /// Decoded text of the glyph (may be empty if undecodable).
    pub text: String,
    /// Axis-aligned bounds in user space.
    pub rect: PdfRect,
    /// Exact cell: bottom-left, bottom-right, top-right, top-left (user space).
    pub quad: [(f32, f32); 4],
    /// Text line index (consecutive characters on one baseline share it).
    pub line: usize,
}

impl PageChar {
    pub fn is_space(&self) -> bool {
        !self.text.is_empty() && self.text.chars().all(char::is_whitespace)
    }

    /// Unit axes and extents of the cell: `(origin, ud, vd, width, height)`.
    fn frame(&self) -> Frame {
        let o = self.quad[0];
        let u = (self.quad[1].0 - o.0, self.quad[1].1 - o.1);
        let v = (self.quad[3].0 - o.0, self.quad[3].1 - o.1);
        let hv = v.0.hypot(v.1);
        let wu = u.0.hypot(u.1);
        let vd = if hv > 1e-6 { (v.0 / hv, v.1 / hv) } else { (0.0, 1.0) };
        let ud = if wu > 1e-6 { (u.0 / wu, u.1 / wu) } else { (vd.1, -vd.0) };
        (o, ud, vd, wu, hv)
    }
}

/// All characters of a page.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub chars: Vec<PageChar>,
}

/// A caret hit: position between characters (`0..=len`) and the distance (points) from the
/// point to the nearest character cell.
#[derive(Clone, Copy, Debug)]
pub struct CaretHit {
    pub caret: usize,
    /// Index of the nearest character.
    pub index: usize,
    /// Perpendicular distance from the line band, in multiples of the glyph height.
    pub off_band: f32,
    /// Distance along the baseline beyond the cell, in multiples of the glyph height.
    pub off_line: f32,
}

impl PageText {
    pub fn build(doc: &Document, page_index: usize) -> PageText {
        let Some(page_id) = doc.get_pages().values().copied().nth(page_index) else { return PageText::default() };
        let Some(ops) = page_operations(doc, page_id) else { return PageText::default() };
        let mut chars: Vec<PageChar> = Vec::new();
        let mut line = 0usize;
        for run in text_runs(doc, page_id, &ops) {
            for g in run.glyphs {
                let mut c = PageChar { text: g.text, rect: g.rect, quad: g.quad, line };
                let (.., hv) = c.frame();
                if hv < 1e-3 || !c.rect.x1.is_finite() || !c.rect.y1.is_finite() {
                    continue;
                }
                if let Some(prev) = chars.last() {
                    let (po, pu, pv, pw, ph) = prev.frame();
                    let d = (c.quad[0].0 - po.0, c.quad[0].1 - po.1);
                    let tu = d.0 * pu.0 + d.1 * pu.1;
                    let tv = d.0 * pv.0 + d.1 * pv.1;
                    if tv.abs() > 0.5 * ph.max(hv) || tu < 0.0 || tu - pw > 4.0 * ph.max(hv) {
                        line += 1;
                    }
                }
                c.line = line;
                chars.push(c);
            }
            // A new text-showing operation never joins a previous line implicitly; geometry decides.
        }
        PageText { chars }
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Nearest character to `(x, y)` (user space) with caret position and distances.
    pub fn caret_at(&self, x: f32, y: f32) -> Option<CaretHit> {
        let mut best: Option<(f32, usize, bool, f32, f32)> = None;
        for (i, c) in self.chars.iter().enumerate() {
            let (o, ud, vd, wu, hv) = c.frame();
            let d = (x - o.0, y - o.1);
            let tu = d.0 * ud.0 + d.1 * ud.1;
            let tv = d.0 * vd.0 + d.1 * vd.1;
            let du = (-tu).max(tu - wu).max(0.0);
            let dv = (-tv).max(tv - hv).max(0.0);
            let dist = du * du + 4.0 * dv * dv;
            if best.is_none_or(|b| dist < b.0) {
                best = Some((dist, i, tu > wu / 2.0, dv / hv, du / hv));
            }
        }
        best.map(|(_, i, after, off_band, off_line)| CaretHit { caret: i + usize::from(after), index: i, off_band, off_line })
    }

    /// Caret for a press: only when the point is on or very near a text line.
    pub fn press_caret(&self, x: f32, y: f32) -> Option<CaretHit> {
        self.caret_at(x, y).filter(|h| h.off_band <= 0.4 && h.off_line <= 8.0)
    }

    /// Characters whose centre lies inside `r` (area selection), as a contiguous index set
    /// in content order.
    pub fn chars_in_rect(&self, r: PdfRect) -> Vec<usize> {
        self.chars
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                let cx = (c.rect.x1 + c.rect.x2) / 2.0;
                let cy = (c.rect.y1 + c.rect.y2) / 2.0;
                cx >= r.x1.min(r.x2) && cx <= r.x1.max(r.x2) && cy >= r.y1.min(r.y2) && cy <= r.y1.max(r.y2)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn word_break_between(&self, a: usize, b: usize) -> bool {
        let (ca, cb) = (&self.chars[a], &self.chars[b]);
        if ca.line != cb.line || ca.is_space() || cb.is_space() {
            return true;
        }
        let (o, ud, _, wu, hv) = ca.frame();
        let d = (cb.quad[0].0 - o.0, cb.quad[0].1 - o.1);
        d.0 * ud.0 + d.1 * ud.1 - wu > 0.3 * hv
    }

    /// Half-open character range of the word containing char `i`.
    pub fn word_range(&self, i: usize) -> Option<(usize, usize)> {
        if i >= self.chars.len() || self.chars[i].is_space() {
            return None;
        }
        let (mut s, mut e) = (i, i + 1);
        while s > 0 && !self.word_break_between(s - 1, s) {
            s -= 1;
        }
        while e < self.chars.len() && !self.word_break_between(e - 1, e) {
            e += 1;
        }
        Some((s, e))
    }

    /// Half-open character range of the text line containing char `i` (whitespace trimmed).
    pub fn line_range(&self, i: usize) -> Option<(usize, usize)> {
        let line = self.chars.get(i)?.line;
        let mut s = i;
        let mut e = i + 1;
        while s > 0 && self.chars[s - 1].line == line {
            s -= 1;
        }
        while e < self.chars.len() && self.chars[e].line == line {
            e += 1;
        }
        while s < e && self.chars[s].is_space() {
            s += 1;
        }
        while e > s && self.chars[e - 1].is_space() {
            e -= 1;
        }
        (s < e).then_some((s, e))
    }

    /// One quad per text line covering chars `[start, end)`; `[TLx,TLy, TRx,TRy, BLx,BLy, BRx,BRy]`
    /// (the order Acrobat writes into `/QuadPoints`).
    pub fn quads(&self, start: usize, end: usize) -> Vec<[f32; 8]> {
        self.indexed_quads(&(start.min(self.chars.len())..end.min(self.chars.len())).collect::<Vec<_>>())
    }

    /// Like [`quads`](Self::quads) for an arbitrary ascending set of char indices.
    pub fn indexed_quads(&self, idx: &[usize]) -> Vec<[f32; 8]> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < idx.len() {
            let line = self.chars[idx[k]].line;
            let mut j = k;
            while j < idx.len() && self.chars[idx[j]].line == line {
                j += 1;
            }
            let group = &idx[k..j];
            k = j;
            if group.iter().all(|&i| self.chars[i].is_space()) {
                continue;
            }
            let first = &self.chars[group[0]];
            let (o, ud, vd, _, _) = first.frame();
            let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for &i in group {
                for p in &self.chars[i].quad {
                    let d = (p.0 - o.0, p.1 - o.1);
                    let (tu, tv) = (d.0 * ud.0 + d.1 * ud.1, d.0 * vd.0 + d.1 * vd.1);
                    u0 = u0.min(tu);
                    u1 = u1.max(tu);
                    v0 = v0.min(tv);
                    v1 = v1.max(tv);
                }
            }
            let at = |tu: f32, tv: f32| (o.0 + ud.0 * tu + vd.0 * tv, o.1 + ud.1 * tu + vd.1 * tv);
            let (tl, tr, bl, br) = (at(u0, v1), at(u1, v1), at(u0, v0), at(u1, v0));
            out.push([tl.0, tl.1, tr.0, tr.1, bl.0, bl.1, br.0, br.1]);
        }
        out
    }

    /// Plain text of chars `[start, end)` with spaces / newlines inferred from geometry.
    pub fn text(&self, start: usize, end: usize) -> String {
        let mut s = String::new();
        let end = end.min(self.chars.len());
        for i in start..end {
            if i > start {
                let (p, c) = (&self.chars[i - 1], &self.chars[i]);
                if p.line != c.line {
                    s.push('\n');
                } else if !p.is_space() && !c.is_space() && self.word_break_between(i - 1, i) {
                    s.push(' ');
                }
            }
            s.push_str(&self.chars[i].text);
        }
        s
    }
}

/// Axis-aligned bounds of a quad in `/QuadPoints` order.
pub fn quad_bounds(q: &[f32; 8]) -> PdfRect {
    let xs = [q[0], q[2], q[4], q[6]];
    let ys = [q[1], q[3], q[5], q[7]];
    PdfRect {
        x1: xs.iter().copied().fold(f32::MAX, f32::min),
        y1: ys.iter().copied().fold(f32::MAX, f32::min),
        x2: xs.iter().copied().fold(f32::MIN, f32::max),
        y2: ys.iter().copied().fold(f32::MIN, f32::max),
    }
}
