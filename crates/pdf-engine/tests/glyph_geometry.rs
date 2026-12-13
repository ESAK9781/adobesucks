mod common;
use common::*;
use lopdf::{dictionary, Dictionary, Object, Stream};
use pdf_engine::textsel::PageText;
use pdf_engine::PdfRect;

const PW: f32 = 400.0;
const PH: f32 = 300.0;

fn rects(t: &PageText) -> Vec<PdfRect> {
    t.chars.iter().filter(|c| !c.is_space()).map(|c| c.rect).collect()
}

/// Assert the glyph boxes cover every dark pixel (within 1.5pt) and each visible glyph's box
/// contains some ink.
fn assert_covers_ink(b: &Built, label: &str) -> PageText {
    let t = PageText::build(&b.doc, 0);
    assert!(!t.is_empty(), "{label}: no glyphs");
    let ink = ink(&b.bytes, 4.0);
    let rs = rects(&t);
    let unc = ink.uncovered(&rs, 1.5, PH);
    assert_eq!(unc, 0, "{label}: {unc} ink pixels outside glyph boxes");
    let total = ink.dark.iter().filter(|d| **d).count();
    assert!(total > 50, "{label}: nothing rendered");
    let empty: Vec<_> = t.chars.iter().filter(|c| !c.is_space() && c.text.chars().any(|ch| ch.is_alphanumeric()) && ink.dark_in(c.rect, PH) == 0).map(|c| (c.text.clone(), c.rect)).collect();
    assert!(empty.is_empty(), "{label}: glyph boxes without ink: {empty:?}");
    t
}

fn simple(label: &str, base: &str, content: &str) -> PageText {
    let b = build(PW, PH, 0, content, |d| fonts(d, vec![("F1", std_font(base))]));
    assert_covers_ink(&b, label)
}

#[test]
fn standard_fonts_without_widths() {
    for base in ["Helvetica", "Helvetica-Bold", "Times-Roman", "Times-Bold", "Courier"] {
        simple(base, base, "BT /F1 16 Tf 20 150 Td (Hamburgefonstiv 0123 mmm WWW iii) Tj ET");
    }
}

#[test]
fn char_word_spacing_hscale_rise() {
    let t = simple("Tc/Tw/Tz/Ts", "Helvetica", "BT /F1 14 Tf 2 Tc 10 Tw 80 Tz 30 200 Td (spaced out text here) Tj 5 Ts (up) Tj -5 Ts (down) Tj ET");
    // Rise shifts boxes.
    let ys: Vec<f32> = t.chars.iter().map(|c| c.rect.y1).collect();
    assert!(ys.iter().cloned().fold(f32::MIN, f32::max) - ys.iter().cloned().fold(f32::MAX, f32::min) > 9.0);
}

#[test]
fn tj_kerning_and_leading_ops() {
    simple("TJ", "Times-Roman", "BT /F1 16 Tf 18 TL 30 220 Td [(Ke) 120 (rn) -400 (ed) -1000 (gaps)] TJ T* (next) ' 3 5 (quote) \" ET");
}

#[test]
fn ctm_stack_scaled_and_rotated() {
    simple("cm", "Helvetica", "q 1.5 0 0 1.5 20 20 cm BT /F1 12 Tf 10 100 Td (scaled text) Tj ET Q q 0.866 0.5 -0.5 0.866 200 50 cm BT /F1 14 Tf (rotated 30) Tj ET Q BT /F1 12 Tf 0 1 -1 0 380 40 Tm (vertical) Tj ET");
}

#[test]
fn widths_array_and_missing_width() {
    // Custom widths (all 700, but 'i' = 200).
    let b = build(PW, PH, 0, "BT /F1 18 Tf 30 150 Td (wide mini wide) Tj ET", |d| {
        let mut f = std_font("Helvetica");
        let mut w: Vec<Object> = vec![700.into(); 224];
        w[(b'i' - 32) as usize] = 200.into();
        f.set("FirstChar", 32);
        f.set("LastChar", 255);
        f.set("Widths", Object::Array(w));
        fonts(d, vec![("F1", f)])
    });
    let t = PageText::build(&b.doc, 0);
    let w_i = t.chars.iter().find(|c| c.text == "i").unwrap().rect.width();
    assert!((w_i - 200.0 / 1000.0 * 18.0).abs() < 0.01, "{w_i}");
    let w_w = t.chars[0].rect.width();
    assert!((w_w - 12.6).abs() < 0.01, "{w_w}");
    // Advance of 'w' is 12.6, so the next glyph starts exactly there.
    assert!((t.chars[1].rect.x1 - (30.0 + 12.6)).abs() < 0.01);
}

#[test]
fn ascent_descent_from_descriptor() {
    let b = build(PW, PH, 0, "BT /F1 10 Tf 30 150 Td (Ag) Tj ET", |d| {
        let fdesc = d.add_object(dictionary! { "Type" => "FontDescriptor", "FontName" => "Foo", "Ascent" => 900, "Descent" => -300, "Flags" => 32 });
        let mut f = std_font("Helvetica");
        f.set("FontDescriptor", fdesc);
        fonts(d, vec![("F1", f)])
    });
    let r = PageText::build(&b.doc, 0).chars[0].rect;
    assert!((r.y1 - (150.0 - 3.0)).abs() < 0.01 && (r.y2 - (150.0 + 9.0)).abs() < 0.01, "{r:?}");
}

#[test]
fn form_xobject_with_matrix() {
    let b = build(PW, PH, 0, "q 1 0 0 1 10 10 cm /Fm1 Do Q BT /F1 12 Tf 30 250 Td (outer) Tj ET", |d| {
        let mut res = fonts(d, vec![("F1", std_font("Helvetica"))]);
        let form = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 300.into(), 100.into()],
                "Matrix" => vec![2.0.into(), 0.0.into(), 0.0.into(), 2.0.into(), 40.0.into(), 60.0.into()],
                "Resources" => res.clone(),
            },
            b"BT /F1 12 Tf 5 5 Td (inside form) Tj ET".to_vec(),
        );
        let fid = d.add_object(form);
        res.set("XObject", dictionary! { "Fm1" => fid });
        res
    });
    let t = assert_covers_ink(&b, "form");
    // form text origin: (5,5) -> *2 + (40,60) -> + (10,10) = (60, 80); size doubled.
    let first_form = t.chars.iter().find(|c| c.text == "i").unwrap();
    assert!((first_form.quad[0].0 - 60.0).abs() < 0.01 && (first_form.quad[0].1 - (80.0 - 0.2 * 24.0)).abs() < 0.01, "{:?}", first_form.quad);
}

#[test]
fn type0_identity_h_with_w_array() {
    let b = build(PW, PH, 0, "BT /F1 10 Tf 20 100 Td <00010002000300040005> Tj ET", |d| {
        let cid = d.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "Foo",
            "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
            "DW" => 1000,
            // cid 1 = 500, cids 2..3 = 250, cid 4 = 800 (array form), default for 5.
            "W" => vec![1.into(), vec![500.into()].into(), 2.into(), 3.into(), 250.into(), 4.into(), vec![800.into()].into()],
        });
        let f = dictionary! { "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "Foo", "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()] };
        fonts(d, vec![("F1", f)])
    });
    let t = PageText::build(&b.doc, 0);
    assert_eq!(t.chars.len(), 5);
    let xs: Vec<f32> = t.chars.iter().map(|c| c.rect.x1).collect();
    let expect = [20.0, 25.0, 27.5, 30.0, 38.0];
    for (x, e) in xs.iter().zip(expect) {
        assert!((x - e).abs() < 0.01, "{xs:?}");
    }
    assert!((t.chars[4].rect.width() - 10.0).abs() < 0.01);
}

#[test]
fn type3_font_matrix() {
    let b = build(PW, PH, 0, "BT /F1 10 Tf 30 150 Td (aab) Tj ET", |d| {
        let a = d.add_object(Stream::new(Dictionary::new(), b"600 0 0 0 500 700 d1 0 0 500 700 re f".to_vec()));
        let bb = d.add_object(Stream::new(Dictionary::new(), b"800 0 0 0 700 700 d1 0 0 700 700 re f".to_vec()));
        let f = dictionary! {
            "Type" => "Font", "Subtype" => "Type3",
            "FontBBox" => vec![0.into(), 0.into(), 800.into(), 700.into()],
            "FontMatrix" => vec![0.001.into(), 0.0.into(), 0.0.into(), 0.001.into(), 0.0.into(), 0.0.into()],
            "CharProcs" => dictionary! { "a" => a, "b" => bb },
            "Encoding" => dictionary! { "Type" => "Encoding", "Differences" => vec![97.into(), Object::Name(b"a".to_vec()), Object::Name(b"b".to_vec())] },
            "FirstChar" => 97, "LastChar" => 98, "Widths" => vec![600.into(), 800.into()],
        };
        fonts(d, vec![("F1", f)])
    });
    let t = PageText::build(&b.doc, 0);
    let xs: Vec<f32> = t.chars.iter().map(|c| c.rect.x1).collect();
    assert!((xs[1] - 36.0).abs() < 0.01 && (xs[2] - 42.0).abs() < 0.01, "{xs:?}");
    assert!((t.chars[0].rect.y2 - (150.0 + 7.0)).abs() < 0.01, "{:?}", t.chars[0].rect);
    let ink = ink(&b.bytes, 4.0);
    assert!(ink.uncovered(&rects(&t), 1.0, PH) == 0);
}

#[test]
fn words_lines_and_quads() {
    let b = build(PW, PH, 0, "BT /F1 12 Tf 14 TL 30 200 Td (alpha beta gamma) Tj T* (delta epsilon) Tj ET", |d| fonts(d, vec![("F1", std_font("Helvetica"))]));
    let t = PageText::build(&b.doc, 0);
    let s = t.text(0, t.chars.len());
    assert_eq!(s, "alpha beta gamma\ndelta epsilon");
    let beta = t.chars.iter().position(|c| c.text == "b").unwrap();
    assert_eq!(t.text(t.word_range(beta).unwrap().0, t.word_range(beta).unwrap().1), "beta");
    let l2 = t.chars.iter().position(|c| c.text == "d").unwrap();
    let (a, e) = t.line_range(l2 + 2).unwrap();
    assert_eq!(t.text(a, e), "delta epsilon");
    // Selection from the middle of line 1 to the middle of line 2: two quads.
    let g = t.chars.iter().position(|c| c.text == "g").unwrap();
    let q = t.quads(g, l2 + 3);
    assert_eq!(q.len(), 2);
    // Caret hit testing at the middle of 'beta'.
    let c = &t.chars[beta + 1];
    let hit = t.press_caret((c.rect.x1 + c.rect.x2) / 2.0 + 0.1, (c.rect.y1 + c.rect.y2) / 2.0).unwrap();
    assert_eq!(hit.caret, beta + 2);
    assert!(t.press_caret(200.0, 20.0).is_none());
}

#[test]
fn rotated_text_quad_is_oriented() {
    let b = build(PW, PH, 0, "BT /F1 12 Tf 0 1 -1 0 200 100 Tm (up) Tj ET", |d| fonts(d, vec![("F1", std_font("Helvetica"))]));
    let t = PageText::build(&b.doc, 0);
    let q = t.quads(0, 2);
    assert_eq!(q.len(), 1);
    let r = pdf_engine::textsel::quad_bounds(&q[0]);
    // Rotated 90deg ccw: extends along +y, ascent to the left (-x).
    assert!(r.height() > 10.0 && r.width() > 11.0 && r.width() < 13.0, "{r:?}");
    assert!((r.x2 - 202.4).abs() < 0.05 && (r.x1 - 190.4).abs() < 0.05, "{r:?}");
}

#[test]
fn markup_annotation_roundtrip_with_quads() {
    let mut b = build(PW, PH, 0, "BT /F1 12 Tf 14 TL 30 200 Td (alpha beta gamma) Tj T* (delta epsilon) Tj ET", |d| fonts(d, vec![("F1", std_font("Helvetica"))]));
    let t = PageText::build(&b.doc, 0);
    let quads = t.quads(6, t.chars.len() - 3);
    assert_eq!(quads.len(), 2);
    let info = pdf_engine::AnnotationInfo {
        id: "hl".into(),
        page_index: 0,
        kind: pdf_engine::AnnotationKind::Highlight,
        rect: PdfRect::new(0.0, 0.0, 1.0, 1.0),
        contents: None,
        author: None,
        color: [1.0, 1.0, 0.0],
        opacity: 0.4,
        ink_paths: vec![],
    };
    pdf_engine::annotations::add_markup_annotation(&mut b.doc, &info, &quads).unwrap();
    let got = pdf_engine::annotations::annotation_quads(&b.doc, 0, "hl");
    assert_eq!(got, quads);
    let mut bytes = Vec::new();
    b.doc.save_to(&mut bytes).unwrap();
    let ink_with = ink(&bytes, 2.0);
    // The yellow multiply fill is not "dark", so the dark ink (text) must be unchanged.
    assert!(ink_with.bbox.is_some());
    let page = pdf_engine::render::render_page_from_bytes(&bytes, 0, 2.0).unwrap();
    let px = |x: f32, y: f32| {
        let (ix, iy) = ((x * 2.0) as usize, ((PH - y) * 2.0) as usize);
        let o = (iy * page.width as usize + ix) * 4;
        [page.rgba[o], page.rgba[o + 1], page.rgba[o + 2]]
    };
    // Inside the first quad, in the blank band above the x-height: yellow (low blue); outside: white.
    let q = pdf_engine::textsel::quad_bounds(&quads[0]);
    let inside = px(q.x2 - 2.0, q.y2 - 0.6);
    assert!(inside[0] > 230 && inside[2] < 180, "inside {inside:?}");
    let outside = px(5.0, (q.y1 + q.y2) / 2.0);
    assert_eq!(outside, [255, 255, 255], "outside");
}
