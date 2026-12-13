//! Debug aid: render a PDF page and overlay every glyph cell (red outline) and per-line
//! selection quads for the whole page (blue), written to a PNG.
//!
//!   cargo run -p pdf-engine --example glyph_debug -- in.pdf PAGE out.png [scale]

use image::{Rgba, RgbaImage};
use pdf_engine::textsel::PageText;

fn line(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), c: Rgba<u8>) {
    let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) as usize).max(1);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        if x >= 0.0 && y >= 0.0 && (x as u32) < img.width() && (y as u32) < img.height() {
            img.put_pixel(x as u32, y as u32, c);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: glyph_debug in.pdf PAGE(0-based) out.png [scale]");
        std::process::exit(2);
    }
    let bytes = std::fs::read(&args[1]).expect("read pdf");
    let page: usize = args[2].parse().expect("page");
    let scale: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1.5);
    let doc = lopdf::Document::load_mem(&bytes).expect("parse");
    let r = pdf_engine::render::render_page_from_bytes(&bytes, page, scale).expect("render");
    let mut img = RgbaImage::from_raw(r.width, r.height, r.rgba.clone()).unwrap();
    let t = PageText::build(&doc, page);
    let info = pdf_engine::pages::list_page_infos(&doc).into_iter().nth(page);
    let map = |p: (f32, f32)| -> (f32, f32) {
        match &info {
            Some(i) => {
                let (dx, dy) = i.pdf_to_display(p.0, p.1);
                (dx * r.scale, dy * r.scale)
            }
            None => (p.0 * r.scale, (r.page_height_pt - p.1) * r.scale),
        }
    };
    for c in &t.chars {
        let q: Vec<_> = c.quad.iter().map(|p| map(*p)).collect();
        for k in 0..4 {
            line(&mut img, q[k], q[(k + 1) % 4], Rgba([255, 0, 0, 255]));
        }
    }
    for q in t.quads(0, t.chars.len()) {
        let p = [map((q[0], q[1])), map((q[2], q[3])), map((q[6], q[7])), map((q[4], q[5]))];
        for k in 0..4 {
            line(&mut img, p[k], p[(k + 1) % 4], Rgba([0, 80, 255, 255]));
        }
    }
    img.save(&args[3]).expect("save");
    println!("{} chars, {} lines -> {}", t.chars.len(), t.quads(0, t.chars.len()).len(), args[3]);
}
