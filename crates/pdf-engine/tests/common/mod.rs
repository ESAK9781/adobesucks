#![allow(dead_code)]
//! Test PDF construction + ink measurement helpers shared by the glyph-geometry tests and the
//! debug example.

use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use pdf_engine::PdfRect;

pub struct Built {
    pub bytes: Vec<u8>,
    pub doc: Document,
}

/// One-page document: `content` is the page stream; `setup` registers fonts / xobjects on the
/// document and returns the `/Resources` dictionary.
pub fn build(w: f32, h: f32, rotate: i64, content: &str, setup: impl FnOnce(&mut Document) -> Dictionary) -> Built {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let res = setup(&mut doc);
    let cid = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let mut page = dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
        "Resources" => Object::Dictionary(res),
        "Contents" => cid,
    };
    if rotate != 0 {
        page.set("Rotate", rotate);
    }
    let page_id = doc.add_object(page);
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1 }),
    );
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let doc = Document::load_mem(&bytes).unwrap();
    Built { bytes, doc }
}

pub fn std_font(base: &str) -> Dictionary {
    dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => base, "Encoding" => "WinAnsiEncoding" }
}

pub fn fonts(doc: &mut Document, list: Vec<(&str, Dictionary)>) -> Dictionary {
    let mut fd = Dictionary::new();
    for (n, d) in list {
        let id = doc.add_object(Object::Dictionary(d));
        fd.set(n, id);
    }
    dictionary! { "Font" => Object::Dictionary(fd) }
}

/// Bounding box (user space, y up, upright page) of dark pixels, plus the dark-pixel mask.
pub struct Ink {
    pub bbox: Option<PdfRect>,
    pub w: usize,
    pub h: usize,
    pub scale: f32,
    pub dark: Vec<bool>,
}

pub fn ink(bytes: &[u8], scale: f32) -> Ink {
    let r = pdf_engine::render::render_page_from_bytes(bytes, 0, scale).unwrap();
    let (w, h) = (r.width as usize, r.height as usize);
    let mut dark = vec![false; w * h];
    let (mut x1, mut y1, mut x2, mut y2) = (usize::MAX, usize::MAX, 0usize, 0usize);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            let p = &r.rgba[(y * w + x) * 4..(y * w + x) * 4 + 3];
            if (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3 < 140 {
                dark[y * w + x] = true;
                any = true;
                x1 = x1.min(x);
                y1 = y1.min(y);
                x2 = x2.max(x + 1);
                y2 = y2.max(y + 1);
            }
        }
    }
    let s = r.scale;
    let bbox = any.then(|| PdfRect {
        x1: x1 as f32 / s,
        x2: x2 as f32 / s,
        y1: r.page_height_pt - y2 as f32 / s,
        y2: r.page_height_pt - y1 as f32 / s,
    });
    Ink { bbox, w, h, scale: s, dark }
}

impl Ink {
    /// Number of dark pixels inside `r` (user space, upright page of height `page_h`).
    pub fn dark_in(&self, r: PdfRect, page_h: f32) -> usize {
        let s = self.scale;
        let (x1, x2) = ((r.x1 * s).floor().max(0.0) as usize, ((r.x2 * s).ceil() as usize).min(self.w));
        let (y1, y2) = (((page_h - r.y2) * s).floor().max(0.0) as usize, (((page_h - r.y1) * s).ceil() as usize).min(self.h));
        let mut n = 0;
        for y in y1..y2 {
            for x in x1..x2 {
                if self.dark[y * self.w + x] {
                    n += 1;
                }
            }
        }
        n
    }

    /// Dark pixels NOT covered by any of `rects` (each grown by `grow` points).
    pub fn uncovered(&self, rects: &[PdfRect], grow: f32, page_h: f32) -> usize {
        let s = self.scale;
        let mut n = 0;
        for y in 0..self.h {
            for x in 0..self.w {
                if !self.dark[y * self.w + x] {
                    continue;
                }
                let (px, py) = ((x as f32 + 0.5) / s, page_h - (y as f32 + 0.5) / s);
                if !rects.iter().any(|r| px >= r.x1 - grow && px <= r.x2 + grow && py >= r.y1 - grow && py <= r.y2 + grow) {
                    n += 1;
                }
            }
        }
        n
    }
}
