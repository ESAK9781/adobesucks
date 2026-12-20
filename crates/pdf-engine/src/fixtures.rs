//! Programmatic PDF test fixture generator for integration tests & UI demos.
//!
//! Generates valid, realistic PDF byte buffers in pure Rust using `pdf_writer`
//! and `lopdf` covering every adobesucks feature:
//! - Standard multi-page documents (`make_simple_pdf`)
//! - Interactive AcroForm documents with filled fields, checkboxes, dropdowns,
//!   signed and unsigned signature blocks (`make_form_pdf`)
//! - Adobe post-signature locked PDFs with `/Perms`, `/DocMDP`, `/UR3`, `/Lock`,
//!   and `ReadOnly` fields (`make_locked_pdf`)
//! - Dynamic XFA PDFs with static fallback notice + real `template` & `datasets`
//!   XML packets (`make_xfa_pdf`)
//! - PDF Portfolios with `/Collection`, cover sheet, and 3 embedded files
//!   (`make_portfolio_pdf`)

use crate::types::{PdfError, PdfResult};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use lopdf::{dictionary, Document, Object, ObjectId, Stream, StringFormat};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
use std::io::Write;
use std::path::{Path, PathBuf};

const PAGE_WIDTH: f32 = 612.0;
const PAGE_HEIGHT: f32 = 792.0;

/// Compress bytes with zlib/FlateDecode for PDF streams.
fn flate_compress(data: &[u8]) -> PdfResult<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data)?;
    Ok(encoder.finish()?)
}

/// Escape text for PDF literal string in raw content streams.
fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

/// Helper to draw a line of text at `(x, y)` in a `pdf_writer::Content` stream.
fn draw_text(
    content: &mut Content,
    font: Name<'_>,
    size: f32,
    x: f32,
    y: f32,
    rgb: (f32, f32, f32),
    text: &str,
) {
    content.save_state();
    content.set_fill_rgb(rgb.0, rgb.1, rgb.2);
    content.begin_text();
    content.set_font(font, size);
    content.next_line(x, y);
    content.show(Str(text.as_bytes()));
    content.end_text();
    content.restore_state();
}

/// Helper to draw a filled and/or stroked rectangle in `pdf_writer::Content`.
fn draw_box(
    content: &mut Content,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fill: Option<(f32, f32, f32)>,
    stroke: Option<(f32, f32, f32)>,
    line_width: f32,
) {
    content.save_state();
    if let Some((r, g, b)) = fill {
        content.set_fill_rgb(r, g, b);
    }
    if let Some((r, g, b)) = stroke {
        content.set_stroke_rgb(r, g, b);
        content.set_line_width(line_width);
    }
    content.rect(x, y, w, h);
    match (fill.is_some(), stroke.is_some()) {
        (true, true) => content.fill_nonzero_and_stroke(),
        (true, false) => content.fill_nonzero(),
        (false, true) => content.stroke(),
        (false, false) => content.end_path(),
    };
    content.restore_state();
}

/// Generate a clean multi-page PDF with crisp typography (Helvetica headers,
/// body paragraphs, page numbers, subtle colored header bar, and vector boxes).
pub fn make_simple_pdf(title: &str, pages: usize) -> PdfResult<Vec<u8>> {
    let page_count = pages.max(1);
    let mut pdf = Pdf::new();

    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let info_id = Ref::new(3);
    let font_regular_id = Ref::new(4);
    let font_bold_id = Ref::new(5);

    let mut next_id = 6;
    let mut page_ids = Vec::with_capacity(page_count);
    let mut content_ids = Vec::with_capacity(page_count);
    for _ in 0..page_count {
        page_ids.push(Ref::new(next_id));
        next_id += 1;
        content_ids.push(Ref::new(next_id));
        next_id += 1;
    }

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id)
        .kids(page_ids.iter().copied())
        .count(page_count as i32);

    let mut info = pdf.document_info(info_id);
    info.title(pdf_writer::TextStr(title));
    info.author(pdf_writer::TextStr("adobesucks Fixture Generator"));
    info.subject(pdf_writer::TextStr("Sample multi-page standard PDF document"));
    info.creator(pdf_writer::TextStr("adobesucks"));
    info.producer(pdf_writer::TextStr("adobesucks pdf-engine"));
    info.finish();

    pdf.type1_font(font_regular_id).base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold_id)
        .base_font(Name(b"Helvetica-Bold"));

    let paragraphs = [
        "adobesucks is a lightweight, native Rust PDF viewer, editor, and Adobe-restriction destroyer.",
        "This programmatically generated fixture exercises clean vector typography, multi-page navigation,",
        "full-text search, page manipulation (merge, split, rotate, watermark, Bates), and high-DPI rendering.",
        "Every page uses standard PDF 1.7 structures with crisp Helvetica typography, structured callout boxes,",
        "and consistent margins suitable for both automated tests and interactive UI demonstrations.",
    ];

    for idx in 0..page_count {
        let page_num = idx + 1;
        let mut page = pdf.page(page_ids[idx]);
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT));
        page.contents(content_ids[idx]);
        {
            let mut resources = page.resources();
            let mut fonts = resources.fonts();
            fonts.pair(Name(b"F1"), font_regular_id);
            fonts.pair(Name(b"F2"), font_bold_id);
        }
        page.finish();

        let mut content = Content::new();

        // Top subtle colored header bar
        draw_box(
            &mut content,
            0.0,
            PAGE_HEIGHT - 64.0,
            PAGE_WIDTH,
            64.0,
            Some((0.11, 0.22, 0.38)),
            None,
            0.0,
        );
        // Accent stripe under header bar
        draw_box(
            &mut content,
            0.0,
            PAGE_HEIGHT - 68.0,
            PAGE_WIDTH,
            4.0,
            Some((0.23, 0.56, 0.88)),
            None,
            0.0,
        );

        draw_text(
            &mut content,
            Name(b"F2"),
            18.0,
            48.0,
            PAGE_HEIGHT - 40.0,
            (1.0, 1.0, 1.0),
            title,
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            10.0,
            PAGE_WIDTH - 120.0,
            PAGE_HEIGHT - 38.0,
            (0.82, 0.89, 0.98),
            &format!("Section {page_num:02}"),
        );

        // Section heading
        draw_text(
            &mut content,
            Name(b"F2"),
            15.0,
            48.0,
            PAGE_HEIGHT - 110.0,
            (0.12, 0.16, 0.22),
            &format!("Page {page_num} — Overview & Document Content"),
        );

        // Subtle divider line
        content.save_state();
        content.set_stroke_rgb(0.82, 0.85, 0.90);
        content.set_line_width(1.0);
        content.move_to(48.0, PAGE_HEIGHT - 120.0);
        content.line_to(PAGE_WIDTH - 48.0, PAGE_HEIGHT - 120.0);
        content.stroke();
        content.restore_state();

        // Body paragraphs
        let mut y = PAGE_HEIGHT - 148.0;
        for line in &paragraphs {
            draw_text(
                &mut content,
                Name(b"F1"),
                11.0,
                48.0,
                y,
                (0.20, 0.23, 0.28),
                line,
            );
            y -= 18.0;
        }

        // Vector summary card
        draw_box(
            &mut content,
            48.0,
            PAGE_HEIGHT - 360.0,
            PAGE_WIDTH - 96.0,
            96.0,
            Some((0.95, 0.97, 0.99)),
            Some((0.76, 0.83, 0.92)),
            1.0,
        );
        draw_text(
            &mut content,
            Name(b"F2"),
            12.0,
            64.0,
            PAGE_HEIGHT - 288.0,
            (0.11, 0.22, 0.38),
            &format!("Document Card — Page {page_num} of {page_count}"),
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            10.5,
            64.0,
            PAGE_HEIGHT - 310.0,
            (0.25, 0.30, 0.36),
            &format!("Title: {title}"),
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            10.5,
            64.0,
            PAGE_HEIGHT - 328.0,
            (0.25, 0.30, 0.36),
            "Status: Standard Unrestricted PDF 1.7 | Fonts: Helvetica / Helvetica-Bold",
        );

        // Two side-by-side vector metric boxes
        draw_box(
            &mut content,
            48.0,
            PAGE_HEIGHT - 465.0,
            248.0,
            82.0,
            Some((0.98, 0.98, 0.99)),
            Some((0.84, 0.86, 0.90)),
            0.8,
        );
        draw_text(
            &mut content,
            Name(b"F2"),
            11.0,
            62.0,
            PAGE_HEIGHT - 405.0,
            (0.15, 0.20, 0.28),
            "Typography & Vector Check",
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            9.5,
            62.0,
            PAGE_HEIGHT - 426.0,
            (0.35, 0.39, 0.45),
            "Clean anti-aliased outlines and strokes",
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            9.5,
            62.0,
            PAGE_HEIGHT - 442.0,
            (0.35, 0.39, 0.45),
            "US Letter 612 x 792 pt media box",
        );

        draw_box(
            &mut content,
            316.0,
            PAGE_HEIGHT - 465.0,
            248.0,
            82.0,
            Some((0.98, 0.98, 0.99)),
            Some((0.84, 0.86, 0.90)),
            0.8,
        );
        draw_text(
            &mut content,
            Name(b"F2"),
            11.0,
            330.0,
            PAGE_HEIGHT - 405.0,
            (0.15, 0.20, 0.28),
            "Searchable Text Verification",
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            9.5,
            330.0,
            PAGE_HEIGHT - 426.0,
            (0.35, 0.39, 0.45),
            &format!("Marker token: ADOBESUCKS-PAGE-{page_num:02}"),
        );
        draw_text(
            &mut content,
            Name(b"F1"),
            9.5,
            330.0,
            PAGE_HEIGHT - 442.0,
            (0.35, 0.39, 0.45),
            "Ready for annotations, watermarks, & Bates",
        );

        // Footer divider & page number
        content.save_state();
        content.set_stroke_rgb(0.84, 0.86, 0.90);
        content.set_line_width(0.75);
        content.move_to(48.0, 52.0);
        content.line_to(PAGE_WIDTH - 48.0, 52.0);
        content.stroke();
        content.restore_state();

        draw_text(
            &mut content,
            Name(b"F1"),
            9.0,
            48.0,
            34.0,
            (0.45, 0.49, 0.55),
            "Generated by adobesucks Test Fixture Suite",
        );
        draw_text(
            &mut content,
            Name(b"F2"),
            9.0,
            PAGE_WIDTH - 108.0,
            34.0,
            (0.30, 0.35, 0.42),
            &format!("Page {page_num} of {page_count}"),
        );

        let stream_bytes = content.finish();
        pdf.stream(content_ids[idx], &stream_bytes);
    }

    Ok(pdf.finish())
}

/// Build an appearance Form XObject stream (`lopdf::ObjectId`) for a widget annotation.
fn create_ap_stream(
    doc: &mut Document,
    width: f32,
    height: f32,
    font_id: ObjectId,
    content_ops: &str,
) -> ObjectId {
    let resources = dictionary! {
        "Font" => dictionary! {
            "Helv" => Object::Reference(font_id),
        }
    };
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "FormType" => 1,
        "BBox" => vec![
            0.into(),
            0.into(),
            Object::Real(f64::from(width)),
            Object::Real(f64::from(height)),
        ],
        "Resources" => Object::Dictionary(resources),
    };
    doc.add_object(Stream::new(dict, content_ops.as_bytes().to_vec()))
}

/// Build a text field widget annotation and return its `ObjectId`.
#[allow(clippy::too_many_arguments)]
fn add_text_field(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    name: &str,
    tooltip: &str,
    value: &str,
    rect: [f32; 4],
    flags: i64,
) -> ObjectId {
    let w = (rect[2] - rect[0]).abs();
    let h = (rect[3] - rect[1]).abs();
    let escaped = pdf_escape(value);
    let text_y = if flags & 4096 != 0 {
        (h - 16.0).max(6.0)
    } else {
        ((h - 10.0) * 0.5).max(4.0)
    };
    let ap_ops = format!(
        "q 0.98 0.99 1.0 rg 0 0 {w:.2} {h:.2} re f 0.65 0.72 0.82 RG 0.8 w 0.4 0.4 {bw:.2} {bh:.2} re S Q\n\
         /Tx BMC q BT /Helv 10 Tf 0.10 0.14 0.20 rg 6 {text_y:.2} Td ({escaped}) Tj ET Q EMC",
        bw = (w - 0.8).max(1.0),
        bh = (h - 0.8).max(1.0),
    );
    let ap_id = create_ap_stream(doc, w, h, font_id, &ap_ops);

    let field_dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Tx",
        "T" => Object::String(name.as_bytes().to_vec(), StringFormat::Literal),
        "TU" => Object::String(tooltip.as_bytes().to_vec(), StringFormat::Literal),
        "V" => Object::String(value.as_bytes().to_vec(), StringFormat::Literal),
        "DV" => Object::String(value.as_bytes().to_vec(), StringFormat::Literal),
        "Ff" => flags,
        "DA" => Object::String(b"/Helv 10 Tf 0.10 0.14 0.20 rg".to_vec(), StringFormat::Literal),
        "Rect" => vec![
            Object::Real(f64::from(rect[0])),
            Object::Real(f64::from(rect[1])),
            Object::Real(f64::from(rect[2])),
            Object::Real(f64::from(rect[3])),
        ],
        "F" => 4,
        "P" => Object::Reference(page_id),
        "AP" => dictionary! {
            "N" => Object::Reference(ap_id),
        },
    };
    doc.add_object(field_dict)
}

/// Build a checkbox widget annotation and return its `ObjectId`.
#[allow(clippy::too_many_arguments)]
fn add_checkbox_field(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    name: &str,
    tooltip: &str,
    checked: bool,
    rect: [f32; 4],
) -> ObjectId {
    let w = (rect[2] - rect[0]).abs();
    let h = (rect[3] - rect[1]).abs();

    let on_ops = format!(
        "q 0.94 0.97 1.0 rg 0 0 {w:.2} {h:.2} re f \
         0.16 0.45 0.82 RG 1.2 w 0.6 0.6 {bw:.2} {bh:.2} re S \
         0.11 0.36 0.72 RG 2.0 w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l {x3:.2} {y3:.2} l S Q",
        bw = (w - 1.2).max(1.0),
        bh = (h - 1.2).max(1.0),
        x1 = w * 0.20,
        y1 = h * 0.50,
        x2 = w * 0.42,
        y2 = h * 0.24,
        x3 = w * 0.82,
        y3 = h * 0.78,
    );
    let off_ops = format!(
        "q 1.0 1.0 1.0 rg 0 0 {w:.2} {h:.2} re f \
         0.55 0.60 0.68 RG 1.0 w 0.5 0.5 {bw:.2} {bh:.2} re S Q",
        bw = (w - 1.0).max(1.0),
        bh = (h - 1.0).max(1.0),
    );
    let on_id = create_ap_stream(doc, w, h, font_id, &on_ops);
    let off_id = create_ap_stream(doc, w, h, font_id, &off_ops);

    let state = if checked { "Yes" } else { "Off" };

    let field_dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Btn",
        "T" => Object::String(name.as_bytes().to_vec(), StringFormat::Literal),
        "TU" => Object::String(tooltip.as_bytes().to_vec(), StringFormat::Literal),
        "V" => Object::Name(state.as_bytes().to_vec()),
        "AS" => Object::Name(state.as_bytes().to_vec()),
        "Ff" => 0,
        "Rect" => vec![
            Object::Real(f64::from(rect[0])),
            Object::Real(f64::from(rect[1])),
            Object::Real(f64::from(rect[2])),
            Object::Real(f64::from(rect[3])),
        ],
        "F" => 4,
        "P" => Object::Reference(page_id),
        "AP" => dictionary! {
            "N" => dictionary! {
                "Yes" => Object::Reference(on_id),
                "Off" => Object::Reference(off_id),
            },
        },
    };
    doc.add_object(field_dict)
}

/// Build a dropdown (combo box) widget annotation and return its `ObjectId`.
#[allow(clippy::too_many_arguments)]
fn add_dropdown_field(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    name: &str,
    tooltip: &str,
    options: &[&str],
    value: &str,
    rect: [f32; 4],
) -> ObjectId {
    let w = (rect[2] - rect[0]).abs();
    let h = (rect[3] - rect[1]).abs();
    let escaped = pdf_escape(value);
    let text_y = ((h - 10.0) * 0.5).max(4.0);
    let ap_ops = format!(
        "q 0.98 0.99 1.0 rg 0 0 {w:.2} {h:.2} re f \
         0.65 0.72 0.82 RG 0.8 w 0.4 0.4 {bw:.2} {bh:.2} re S \
         0.40 0.46 0.54 rg {ax1:.2} {ay1:.2} m {ax2:.2} {ay1:.2} l {ax3:.2} {ay2:.2} l f Q\n\
         /Tx BMC q BT /Helv 10 Tf 0.10 0.14 0.20 rg 6 {text_y:.2} Td ({escaped}) Tj ET Q EMC",
        bw = (w - 0.8).max(1.0),
        bh = (h - 0.8).max(1.0),
        ax1 = w - 16.0,
        ax2 = w - 8.0,
        ax3 = w - 12.0,
        ay1 = h * 0.60,
        ay2 = h * 0.35,
    );
    let ap_id = create_ap_stream(doc, w, h, font_id, &ap_ops);

    let opt_array: Vec<Object> = options
        .iter()
        .map(|o| Object::String(o.as_bytes().to_vec(), StringFormat::Literal))
        .collect();

    // Ff bit 18 (1 << 17 = 131072) indicates Combo dropdown
    let field_dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Ch",
        "T" => Object::String(name.as_bytes().to_vec(), StringFormat::Literal),
        "TU" => Object::String(tooltip.as_bytes().to_vec(), StringFormat::Literal),
        "Opt" => Object::Array(opt_array),
        "V" => Object::String(value.as_bytes().to_vec(), StringFormat::Literal),
        "DV" => Object::String(value.as_bytes().to_vec(), StringFormat::Literal),
        "Ff" => 131072,
        "DA" => Object::String(b"/Helv 10 Tf 0.10 0.14 0.20 rg".to_vec(), StringFormat::Literal),
        "Rect" => vec![
            Object::Real(f64::from(rect[0])),
            Object::Real(f64::from(rect[1])),
            Object::Real(f64::from(rect[2])),
            Object::Real(f64::from(rect[3])),
        ],
        "F" => 4,
        "P" => Object::Reference(page_id),
        "AP" => dictionary! {
            "N" => Object::Reference(ap_id),
        },
    };
    doc.add_object(field_dict)
}

/// Build a signed signature field (with `/V` signature dict and visible `/AP /N`
/// appearance stream) and return `(field_id, sig_val_id)`.
#[allow(clippy::too_many_arguments)]
fn add_signed_signature_field(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    name: &str,
    signer_name: &str,
    reason: &str,
    location: &str,
    rect: [f32; 4],
) -> (ObjectId, ObjectId) {
    let w = (rect[2] - rect[0]).abs();
    let h = (rect[3] - rect[1]).abs();

    let signer_esc = pdf_escape(signer_name);
    let reason_esc = pdf_escape(reason);
    let loc_esc = pdf_escape(location);

    let ap_ops = format!(
        "q 0.93 0.98 0.95 rg 0 0 {w:.2} {h:.2} re f \
         0.16 0.56 0.34 RG 1.2 w 0.6 0.6 {bw:.2} {bh:.2} re S \
         0.16 0.56 0.34 rg 0 0 5 {h:.2} re f \
         BT /Helv 9.5 Tf 0.08 0.34 0.19 rg 12 {y1:.2} Td (Digitally signed by {signer_esc}) Tj ET \
         BT /Helv 8 Tf 0.20 0.28 0.24 rg 12 {y2:.2} Td (Reason: {reason_esc}) Tj ET \
         BT /Helv 8 Tf 0.20 0.28 0.24 rg 12 {y3:.2} Td (Location: {loc_esc}  |  Date: 2026-01-15 14:30:00 UTC) Tj ET Q",
        bw = (w - 1.2).max(1.0),
        bh = (h - 1.2).max(1.0),
        y1 = h - 18.0,
        y2 = h - 32.0,
        y3 = h - 45.0,
    );
    let ap_id = create_ap_stream(doc, w, h, font_id, &ap_ops);

    // Realistic placeholder CMS payload bytes (valid hex string in /Contents)
    let fake_cms_payload = vec![0x30u8; 64];

    let sig_val_dict = dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "adbe.pkcs7.detached",
        "ByteRange" => vec![0.into(), 120.into(), 260.into(), 180.into()],
        "Contents" => Object::String(fake_cms_payload, StringFormat::Hexadecimal),
        "Name" => Object::String(signer_name.as_bytes().to_vec(), StringFormat::Literal),
        "Reason" => Object::String(reason.as_bytes().to_vec(), StringFormat::Literal),
        "Location" => Object::String(location.as_bytes().to_vec(), StringFormat::Literal),
        "M" => Object::String(b"D:20260115143000Z".to_vec(), StringFormat::Literal),
    };
    let sig_val_id = doc.add_object(sig_val_dict);

    let field_dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Sig",
        "T" => Object::String(name.as_bytes().to_vec(), StringFormat::Literal),
        "TU" => Object::String(format!("Digital Signature ({name})").into_bytes(), StringFormat::Literal),
        "V" => Object::Reference(sig_val_id),
        "Ff" => 0,
        "Rect" => vec![
            Object::Real(f64::from(rect[0])),
            Object::Real(f64::from(rect[1])),
            Object::Real(f64::from(rect[2])),
            Object::Real(f64::from(rect[3])),
        ],
        "F" => 4,
        "P" => Object::Reference(page_id),
        "AP" => dictionary! {
            "N" => Object::Reference(ap_id),
        },
    };
    let field_id = doc.add_object(field_dict);
    (field_id, sig_val_id)
}

/// Build an unsigned signature block ready for signing and return its `ObjectId`.
fn add_unsigned_signature_field(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    name: &str,
    label: &str,
    rect: [f32; 4],
) -> ObjectId {
    let w = (rect[2] - rect[0]).abs();
    let h = (rect[3] - rect[1]).abs();
    let label_esc = pdf_escape(label);

    let ap_ops = format!(
        "q 0.99 0.98 0.94 rg 0 0 {w:.2} {h:.2} re f \
         0.76 0.55 0.18 RG 1.0 w [4 3] 0 d 0.5 0.5 {bw:.2} {bh:.2} re S [] 0 d \
         BT /Helv 9.5 Tf 0.52 0.36 0.08 rg 12 {y1:.2} Td ({label_esc}) Tj ET \
         BT /Helv 8 Tf 0.48 0.44 0.36 rg 12 {y2:.2} Td (Unsigned signature block - click to sign with CAC or certificate) Tj ET Q",
        bw = (w - 1.0).max(1.0),
        bh = (h - 1.0).max(1.0),
        y1 = h - 20.0,
        y2 = h - 35.0,
    );
    let ap_id = create_ap_stream(doc, w, h, font_id, &ap_ops);

    let field_dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Sig",
        "T" => Object::String(name.as_bytes().to_vec(), StringFormat::Literal),
        "TU" => Object::String(label.as_bytes().to_vec(), StringFormat::Literal),
        "Ff" => 0,
        "Rect" => vec![
            Object::Real(f64::from(rect[0])),
            Object::Real(f64::from(rect[1])),
            Object::Real(f64::from(rect[2])),
            Object::Real(f64::from(rect[3])),
        ],
        "F" => 4,
        "P" => Object::Reference(page_id),
        "AP" => dictionary! {
            "N" => Object::Reference(ap_id),
        },
    };
    doc.add_object(field_dict)
}

/// Build the visual background page for the enterprise form PDF using `pdf_writer`.
fn build_form_background_pdf(title: &str) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let info_id = Ref::new(3);
    let font_reg = Ref::new(4);
    let font_bold = Ref::new(5);
    let page_id = Ref::new(6);
    let content_id = Ref::new(7);

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page_id]).count(1);

    let mut info = pdf.document_info(info_id);
    info.title(pdf_writer::TextStr(title));
    info.author(pdf_writer::TextStr("adobesucks Fixture Generator"));
    info.creator(pdf_writer::TextStr("adobesucks"));
    info.producer(pdf_writer::TextStr("adobesucks pdf-engine"));
    info.finish();

    pdf.type1_font(font_reg).base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold).base_font(Name(b"Helvetica-Bold"));

    let mut page = pdf.page(page_id);
    page.parent(pages_id);
    page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT));
    page.contents(content_id);
    {
        let mut resources = page.resources();
        let mut fonts = resources.fonts();
        fonts.pair(Name(b"F1"), font_reg);
        fonts.pair(Name(b"F2"), font_bold);
    }
    page.finish();

    let mut c = Content::new();

    // Header banner
    draw_box(
        &mut c,
        0.0,
        PAGE_HEIGHT - 68.0,
        PAGE_WIDTH,
        68.0,
        Some((0.10, 0.19, 0.34)),
        None,
        0.0,
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        16.0,
        44.0,
        PAGE_HEIGHT - 34.0,
        (1.0, 1.0, 1.0),
        title,
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        9.5,
        44.0,
        PAGE_HEIGHT - 52.0,
        (0.80, 0.87, 0.96),
        "FORM UB-2875  |  SYSTEM AUTHORIZATION & DIGITAL APPROVAL REQUEST",
    );

    // Section 1: Applicant Details
    draw_box(
        &mut c,
        44.0,
        674.0,
        PAGE_WIDTH - 88.0,
        22.0,
        Some((0.92, 0.95, 0.98)),
        Some((0.76, 0.82, 0.90)),
        0.75,
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        10.5,
        52.0,
        681.0,
        (0.10, 0.20, 0.35),
        "SECTION 1 — APPLICANT INFORMATION",
    );

    draw_text(&mut c, Name(b"F2"), 9.5, 48.0, 654.0, (0.20, 0.24, 0.30), "Full Name:");
    draw_text(&mut c, Name(b"F2"), 9.5, 316.0, 654.0, (0.20, 0.24, 0.30), "Rank / Title:");
    draw_text(&mut c, Name(b"F2"), 9.5, 48.0, 604.0, (0.20, 0.24, 0.30), "Department / Unit:");
    draw_text(&mut c, Name(b"F2"), 9.5, 316.0, 604.0, (0.20, 0.24, 0.30), "Priority Level:");
    draw_text(&mut c, Name(b"F2"), 9.5, 48.0, 554.0, (0.20, 0.24, 0.30), "Justification / Notes:");

    // Section 2: Acknowledgments
    draw_box(
        &mut c,
        44.0,
        440.0,
        PAGE_WIDTH - 88.0,
        22.0,
        Some((0.92, 0.95, 0.98)),
        Some((0.76, 0.82, 0.90)),
        0.75,
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        10.5,
        52.0,
        447.0,
        (0.10, 0.20, 0.35),
        "SECTION 2 — COMPLIANCE & NOTIFICATIONS",
    );

    draw_text(
        &mut c,
        Name(b"F1"),
        10.0,
        74.0,
        412.0,
        (0.18, 0.22, 0.28),
        "I certify that all information above is accurate and agree to the security policy.",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        10.0,
        74.0,
        384.0,
        (0.18, 0.22, 0.28),
        "Send optional email notifications when each approval signature is completed.",
    );

    // Section 3: Digital Signatures
    draw_box(
        &mut c,
        44.0,
        336.0,
        PAGE_WIDTH - 88.0,
        22.0,
        Some((0.92, 0.95, 0.98)),
        Some((0.76, 0.82, 0.90)),
        0.75,
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        10.5,
        52.0,
        343.0,
        (0.10, 0.20, 0.35),
        "SECTION 3 — DIGITAL SIGNATURES & APPROVAL CHAIN",
    );

    draw_text(
        &mut c,
        Name(b"F2"),
        9.5,
        48.0,
        318.0,
        (0.15, 0.38, 0.22),
        "1. Approver Signature (Already Signed):",
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        9.5,
        48.0,
        232.0,
        (0.45, 0.32, 0.08),
        "2. Reviewer Signature (Pending):",
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        9.5,
        48.0,
        146.0,
        (0.45, 0.32, 0.08),
        "3. Director Signature (Pending):",
    );

    // Footer
    draw_text(
        &mut c,
        Name(b"F1"),
        8.5,
        44.0,
        32.0,
        (0.45, 0.49, 0.55),
        "adobesucks Interactive Form Fixture — AcroForm fields + Signed & Unsigned Signatures",
    );

    let bytes = c.finish();
    pdf.stream(content_id, &bytes);
    pdf.finish()
}

/// Generate a realistic government/enterprise form PDF with filled text fields,
/// checkboxes, dropdown, one already-signed signature block, and two unsigned
/// signature blocks ready to sign.
pub fn make_form_pdf() -> PdfResult<Vec<u8>> {
    let base_bytes = build_form_background_pdf("Enterprise Authorization Form");
    let mut doc = Document::load_mem(&base_bytes)?;

    let pages = doc.get_pages();
    let page_id = *pages
        .get(&1)
        .ok_or_else(|| PdfError::Other("Missing page 1 in form fixture".into()))?;

    let helv_font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });

    // Text fields
    let f_full_name = add_text_field(
        &mut doc,
        page_id,
        helv_font_id,
        "FullName",
        "Applicant Full Legal Name",
        "Alex Rivera",
        [48.0, 626.0, 296.0, 648.0],
        0,
    );
    let f_rank = add_text_field(
        &mut doc,
        page_id,
        helv_font_id,
        "RankOrTitle",
        "Rank or Position Title",
        "GS-13 Systems Engineer",
        [316.0, 626.0, 564.0, 648.0],
        0,
    );
    let f_dept = add_text_field(
        &mut doc,
        page_id,
        helv_font_id,
        "Department",
        "Department or Division",
        "Cyber Operations Division",
        [48.0, 576.0, 296.0, 598.0],
        0,
    );
    let f_notes = add_text_field(
        &mut doc,
        page_id,
        helv_font_id,
        "Notes",
        "Additional Justification Notes",
        "Requesting standard workspace access and digital signature privileges.",
        [48.0, 480.0, 564.0, 548.0],
        4096, // Multiline
    );

    // Dropdown
    let f_priority = add_dropdown_field(
        &mut doc,
        page_id,
        helv_font_id,
        "Priority",
        "Request Priority Level",
        &["Low", "Medium", "High", "Urgent"],
        "High",
        [316.0, 576.0, 564.0, 598.0],
    );

    // Checkboxes
    let f_agree = add_checkbox_field(
        &mut doc,
        page_id,
        helv_font_id,
        "AgreeTerms",
        "Agree to security policy",
        true,
        [48.0, 408.0, 64.0, 424.0],
    );
    let f_optional = add_checkbox_field(
        &mut doc,
        page_id,
        helv_font_id,
        "OptionalNotice",
        "Optional status email notifications",
        false,
        [48.0, 380.0, 64.0, 396.0],
    );

    // Signatures: 1 already-signed + 2 unsigned
    let (f_approver_sig, _sig_val_id) = add_signed_signature_field(
        &mut doc,
        page_id,
        helv_font_id,
        "ApproverSig",
        "Jane Doe",
        "Approved for release",
        "Washington, DC",
        [48.0, 256.0, 564.0, 312.0],
    );
    let f_reviewer_sig = add_unsigned_signature_field(
        &mut doc,
        page_id,
        helv_font_id,
        "ReviewerSig",
        "Reviewer Signature (Unsigned)",
        [48.0, 170.0, 564.0, 226.0],
    );
    let f_director_sig = add_unsigned_signature_field(
        &mut doc,
        page_id,
        helv_font_id,
        "DirectorSig",
        "Director Signature (Unsigned)",
        [48.0, 84.0, 564.0, 140.0],
    );

    let all_fields = vec![
        Object::Reference(f_full_name),
        Object::Reference(f_rank),
        Object::Reference(f_dept),
        Object::Reference(f_priority),
        Object::Reference(f_notes),
        Object::Reference(f_agree),
        Object::Reference(f_optional),
        Object::Reference(f_approver_sig),
        Object::Reference(f_reviewer_sig),
        Object::Reference(f_director_sig),
    ];

    // Attach widget annotations to Page 1 /Annots
    if let Ok(Object::Dictionary(page_dict)) = doc.get_object_mut(page_id) {
        page_dict.set("Annots", Object::Array(all_fields.clone()));
    }

    // Attach /AcroForm to /Root catalog
    let acroform_dict = dictionary! {
        "Fields" => Object::Array(all_fields),
        "NeedAppearances" => true,
        "SigFlags" => 3,
        "DA" => Object::String(b"/Helv 10 Tf 0 g".to_vec(), StringFormat::Literal),
        "DR" => dictionary! {
            "Font" => dictionary! {
                "Helv" => Object::Reference(helv_font_id),
            },
        },
    };
    let catalog_id = doc.trailer.get(b"Root")?.as_reference()?;
    if let Ok(Object::Dictionary(catalog)) = doc.get_object_mut(catalog_id) {
        catalog.set("AcroForm", Object::Dictionary(acroform_dict));
    }

    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Generate a PDF simulating an Adobe post-signature locked document containing:
/// - `/Root /Perms << /DocMDP ... /UR3 ... >>`
/// - A signature field with `/Lock << /Type /SigFieldLock /Action /All >>`
/// - `/Reference` array with `/DocMDP` and `/FieldMDP` transform methods
/// - `ReadOnly` (`/Ff |= 1`) form fields
pub fn make_locked_pdf() -> PdfResult<Vec<u8>> {
    let form_bytes = make_form_pdf()?;
    let mut doc = Document::load_mem(&form_bytes)?;

    // Locate the signed ApproverSig field and its /V signature dict
    let mut approver_field_id: Option<ObjectId> = None;
    let mut approver_sig_val_id: Option<ObjectId> = None;
    let mut readonly_targets: Vec<ObjectId> = Vec::new();

    for (&obj_id, obj) in &doc.objects {
        if let Object::Dictionary(dict) = obj {
            if let Ok(Object::String(name_bytes, _)) = dict.get(b"T") {
                let name = String::from_utf8_lossy(name_bytes);
                if name == "ApproverSig" {
                    approver_field_id = Some(obj_id);
                    if let Ok(Object::Reference(v_id)) = dict.get(b"V") {
                        approver_sig_val_id = Some(*v_id);
                    }
                } else if matches!(
                    name.as_ref(),
                    "FullName" | "RankOrTitle" | "Department" | "Notes" | "AgreeTerms" | "Priority"
                ) {
                    readonly_targets.push(obj_id);
                }
            }
        }
    }

    // Add /Lock << /Type /SigFieldLock /Action /All >> to ApproverSig
    if let Some(field_id) = approver_field_id {
        let lock_dict = dictionary! {
            "Type" => "SigFieldLock",
            "Action" => "All",
        };
        if let Ok(Object::Dictionary(dict)) = doc.get_object_mut(field_id) {
            dict.set("Lock", Object::Dictionary(lock_dict));
        }
    }

    // Add /Reference with DocMDP + FieldMDP to the signature value dict
    let doc_mdp_sig_id = if let Some(sig_id) = approver_sig_val_id {
        let doc_mdp_ref = dictionary! {
            "Type" => "SigRef",
            "TransformMethod" => "DocMDP",
            "TransformParams" => dictionary! {
                "Type" => "TransformParams",
                "P" => 1,
                "V" => "1.2",
            },
        };
        let field_mdp_ref = dictionary! {
            "Type" => "SigRef",
            "TransformMethod" => "FieldMDP",
            "TransformParams" => dictionary! {
                "Type" => "TransformParams",
                "Action" => "All",
                "V" => "1.2",
            },
        };
        if let Ok(Object::Dictionary(sig_dict)) = doc.get_object_mut(sig_id) {
            sig_dict.set(
                "Reference",
                Object::Array(vec![
                    Object::Dictionary(doc_mdp_ref),
                    Object::Dictionary(field_mdp_ref),
                ]),
            );
        }
        sig_id
    } else {
        doc.add_object(dictionary! {
            "Type" => "Sig",
            "Filter" => "Adobe.PPKLite",
            "SubFilter" => "adbe.pkcs7.detached",
        })
    };

    // Create a UR3 (Adobe Usage Rights) signature dictionary
    let ur3_sig_id = doc.add_object(dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "adbe.pkcs7.sha1",
        "Name" => Object::String(b"Adobe Reader Usage Rights".to_vec(), StringFormat::Literal),
        "Reference" => Object::Array(vec![Object::Dictionary(dictionary! {
            "Type" => "SigRef",
            "TransformMethod" => "UR3",
            "TransformParams" => dictionary! {
                "Type" => "TransformParams",
                "V" => "2.2",
                "Annots" => Object::Array(vec!["Create".into(), "Modify".into()]),
                "Form" => Object::Array(vec!["Add".into(), "FillIn".into()]),
            },
        })]),
    });

    // Set ReadOnly bit (bit 1 = 0x1) on non-signature form fields
    for obj_id in readonly_targets {
        if let Ok(Object::Dictionary(dict)) = doc.get_object_mut(obj_id) {
            let current_ff = dict
                .get(b"Ff")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            dict.set("Ff", current_ff | 1);
        }
    }

    // Attach /Perms << /DocMDP ..., /UR3 ... >> to /Root catalog
    let catalog_id = doc.trailer.get(b"Root")?.as_reference()?;
    if let Ok(Object::Dictionary(catalog)) = doc.get_object_mut(catalog_id) {
        catalog.set(
            "Perms",
            dictionary! {
                "DocMDP" => Object::Reference(doc_mdp_sig_id),
                "UR3" => Object::Reference(ur3_sig_id),
            },
        );
    }

    // Update /Info Title
    if let Ok(Object::Reference(info_id)) = doc.trailer.get(b"Info") {
        let info_id = *info_id;
        if let Ok(Object::Dictionary(info)) = doc.get_object_mut(info_id) {
            info.set(
                "Title",
                Object::String(
                    b"Locked Enterprise Authorization Form".to_vec(),
                    StringFormat::Literal,
                ),
            );
        }
    }

    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Generate a realistic dynamic XFA PDF whose static fallback page displays the
/// classic Adobe "Please wait..." message AND whose `/Root /AcroForm /XFA`
/// contains real `template` and `datasets` XML streams with a multi-section form.
pub fn make_xfa_pdf() -> PdfResult<Vec<u8>> {
    // 1. Build the static fallback PDF page ("Please wait...")
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let info_id = Ref::new(3);
    let font_reg = Ref::new(4);
    let font_bold = Ref::new(5);
    let page_id = Ref::new(6);
    let content_id = Ref::new(7);

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page_id]).count(1);

    let mut info = pdf.document_info(info_id);
    info.title(pdf_writer::TextStr("Dynamic XFA Personnel Clearance Form"));
    info.author(pdf_writer::TextStr("adobesucks Fixture Generator"));
    info.creator(pdf_writer::TextStr("Adobe LiveCycle Designer (Simulated Fixture)"));
    info.producer(pdf_writer::TextStr("adobesucks pdf-engine"));
    info.finish();

    pdf.type1_font(font_reg).base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold).base_font(Name(b"Helvetica-Bold"));

    let mut page = pdf.page(page_id);
    page.parent(pages_id);
    page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT));
    page.contents(content_id);
    {
        let mut resources = page.resources();
        let mut fonts = resources.fonts();
        fonts.pair(Name(b"F1"), font_reg);
        fonts.pair(Name(b"F2"), font_bold);
    }
    page.finish();

    let mut c = Content::new();
    draw_box(
        &mut c,
        56.0,
        520.0,
        PAGE_WIDTH - 112.0,
        180.0,
        Some((0.99, 0.96, 0.94)),
        Some((0.82, 0.36, 0.24)),
        1.5,
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        18.0,
        78.0,
        664.0,
        (0.72, 0.20, 0.12),
        "Please wait...",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        11.5,
        78.0,
        632.0,
        (0.18, 0.18, 0.20),
        "If this message is not eventually replaced by the proper contents of the document,",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        11.5,
        78.0,
        614.0,
        (0.18, 0.18, 0.20),
        "your PDF viewer may not be able to display this type of document.",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        10.0,
        78.0,
        578.0,
        (0.35, 0.35, 0.40),
        "You can upgrade to the latest version of Adobe Reader, or use adobesucks's",
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        10.0,
        78.0,
        560.0,
        (0.11, 0.34, 0.64),
        "Convert XFA to Standard PDF tool to render the real embedded XFA form!",
    );

    let content_bytes = c.finish();
    pdf.stream(content_id, &content_bytes);
    let base_bytes = pdf.finish();

    // 2. Attach real /AcroForm /XFA XML streams via lopdf
    let mut doc = Document::load_mem(&base_bytes)?;

    let preamble_xml = br#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">"#;
    let config_xml = br#"<config xmlns="http://www.xfa.org/schema/xci/3.0/">
  <present>
    <pdf>
      <version>1.7</version>
      <interactive>1</interactive>
      <dynamicRender>required</dynamicRender>
    </pdf>
  </present>
</config>"#;

    let template_xml = br#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
  <subform name="form1" layout="tb" locale="en_US">
    <pageSet>
      <pageArea name="Page1" id="Page1">
        <medium stock="letter" short="8.5in" long="11in"/>
        <contentArea x="0.5in" y="0.5in" w="7.5in" h="10in" name="MainArea"/>
      </pageArea>
    </pageSet>

    <subform name="HeaderSection" layout="tb" w="7.5in">
      <draw name="FormTitle" w="7.5in" h="0.4in">
        <value><text>PERSONNEL CLEARANCE &amp; ACCESS REQUEST (XFA FORM 402)</text></value>
        <font typeface="Helvetica" size="14pt" weight="bold"/>
      </draw>
      <draw name="FormSubtitle" w="7.5in" h="0.25in">
        <value><text>Dynamic XFA Template converted to Standard Interactive PDF by adobesucks</text></value>
        <font typeface="Helvetica" size="9.5pt"/>
      </draw>
      <draw name="HeaderRule" w="7.5in" h="0.05in">
        <value><line slope="/"/></value>
      </draw>
    </subform>

    <subform name="ApplicantSection" layout="position" w="7.5in" h="2.4in">
      <draw name="Section1Header" x="0in" y="0.1in" w="7.5in" h="0.28in">
        <value><text>SECTION 1: APPLICANT DETAILS</text></value>
        <font typeface="Helvetica" size="11pt" weight="bold"/>
      </draw>

      <field name="FullName" x="0in" y="0.5in" w="3.5in" h="0.42in">
        <ui><textEdit/></ui>
        <caption placement="top"><value><text>Full Legal Name</text></value></caption>
      </field>

      <field name="EmployeeId" x="3.8in" y="0.5in" w="3.5in" h="0.42in">
        <ui><textEdit/></ui>
        <caption placement="top"><value><text>Employee / DoD ID</text></value></caption>
      </field>

      <field name="Department" x="0in" y="1.15in" w="3.5in" h="0.42in">
        <ui><textEdit/></ui>
        <caption placement="top"><value><text>Organization / Department</text></value></caption>
      </field>

      <field name="Email" x="3.8in" y="1.15in" w="3.5in" h="0.42in">
        <ui><textEdit/></ui>
        <caption placement="top"><value><text>Official Email Address</text></value></caption>
      </field>

      <field name="ClearanceLevel" x="0in" y="1.8in" w="3.5in" h="0.42in">
        <ui><choiceList open="userControl"/></ui>
        <caption placement="top"><value><text>Requested Clearance Level</text></value></caption>
        <items save="1">
          <text>Unclassified</text>
          <text>Confidential</text>
          <text>Secret</text>
          <text>Top Secret</text>
        </items>
      </field>
    </subform>

    <subform name="ComplianceSection" layout="tb" w="7.5in">
      <draw name="Section2Header" w="7.5in" h="0.28in">
        <value><text>SECTION 2: TRAINING &amp; JUSTIFICATION</text></value>
        <font typeface="Helvetica" size="11pt" weight="bold"/>
      </draw>

      <field name="SecurityBriefingComplete" w="4.5in" h="0.3in">
        <ui><checkButton/></ui>
        <caption placement="right"><value><text>Annual Information Assurance &amp; Security Briefing Completed</text></value></caption>
        <items><integer>1</integer><integer>0</integer></items>
      </field>

      <field name="NeedAdminAccess" w="4.5in" h="0.3in">
        <ui><checkButton/></ui>
        <caption placement="right"><value><text>Requires Privileged Administrator Workstation Access</text></value></caption>
        <items><integer>1</integer><integer>0</integer></items>
      </field>

      <field name="Justification" w="7.3in" h="0.9in">
        <ui><textEdit multiLine="1"/></ui>
        <caption placement="top"><value><text>Mission Justification</text></value></caption>
      </field>
    </subform>

    <subform name="SignatureSection" layout="position" w="7.5in" h="1.3in">
      <draw name="Section3Header" x="0in" y="0.1in" w="7.5in" h="0.28in">
        <value><text>SECTION 3: APPLICANT SIGNATURE</text></value>
        <font typeface="Helvetica" size="11pt" weight="bold"/>
      </draw>

      <field name="ApplicantSignature" x="0in" y="0.48in" w="4.5in" h="0.65in">
        <ui><signature/></ui>
        <caption placement="top"><value><text>Digital Signature (CAC / Smartcard)</text></value></caption>
      </field>
    </subform>
  </subform>
</template>"#;

    let datasets_xml = br#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/">
  <xfa:data>
    <form1>
      <ApplicantSection>
        <FullName>Jordan Taylor</FullName>
        <EmployeeId>EMP-884210</EmployeeId>
        <Department>Mission Engineering Directorate</Department>
        <Email>jordan.taylor@example.gov</Email>
        <ClearanceLevel>Secret</ClearanceLevel>
      </ApplicantSection>
      <ComplianceSection>
        <SecurityBriefingComplete>1</SecurityBriefingComplete>
        <NeedAdminAccess>0</NeedAdminAccess>
        <Justification>Assigned to cross-domain PDF processing and secure document archival initiative.</Justification>
      </ComplianceSection>
      <SignatureSection>
        <ApplicantSignature/>
      </SignatureSection>
    </form1>
  </xfa:data>
</xfa:datasets>"#;

    let postamble_xml = br#"</xdp:xdp>"#;

    let add_xml_stream = |doc: &mut Document, raw: &[u8]| -> PdfResult<ObjectId> {
        let compressed = flate_compress(raw)?;
        let dict = dictionary! {
            "Filter" => "FlateDecode",
            "Length" => compressed.len() as i64,
        };
        Ok(doc.add_object(Stream::new(dict, compressed)))
    };

    let preamble_id = add_xml_stream(&mut doc, preamble_xml)?;
    let config_id = add_xml_stream(&mut doc, config_xml)?;
    let template_id = add_xml_stream(&mut doc, template_xml)?;
    let datasets_id = add_xml_stream(&mut doc, datasets_xml)?;
    let postamble_id = add_xml_stream(&mut doc, postamble_xml)?;

    let xfa_array = Object::Array(vec![
        Object::String(b"preamble".to_vec(), StringFormat::Literal),
        Object::Reference(preamble_id),
        Object::String(b"config".to_vec(), StringFormat::Literal),
        Object::Reference(config_id),
        Object::String(b"template".to_vec(), StringFormat::Literal),
        Object::Reference(template_id),
        Object::String(b"datasets".to_vec(), StringFormat::Literal),
        Object::Reference(datasets_id),
        Object::String(b"postamble".to_vec(), StringFormat::Literal),
        Object::Reference(postamble_id),
    ]);

    let acroform_dict = dictionary! {
        "Fields" => Object::Array(Vec::new()),
        "DynamicRender" => "Required",
        "XFA" => xfa_array,
    };

    let catalog_id = doc.trailer.get(b"Root")?.as_reference()?;
    if let Ok(Object::Dictionary(catalog)) = doc.get_object_mut(catalog_id) {
        catalog.set("AcroForm", Object::Dictionary(acroform_dict));
    }

    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Generate a realistic PDF Portfolio with `/Root /Collection`, an Adobe-style
/// cover sheet page, and `/Root /Names /EmbeddedFiles` containing 3 embedded
/// files: two multi-page PDFs and a plain text notes file (`notes.txt`).
pub fn make_portfolio_pdf() -> PdfResult<Vec<u8>> {
    // 1. Build the cover sheet PDF
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let info_id = Ref::new(3);
    let font_reg = Ref::new(4);
    let font_bold = Ref::new(5);
    let page_id = Ref::new(6);
    let content_id = Ref::new(7);

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page_id]).count(1);

    let mut info = pdf.document_info(info_id);
    info.title(pdf_writer::TextStr("Project Dossier — PDF Portfolio"));
    info.author(pdf_writer::TextStr("adobesucks Fixture Generator"));
    info.creator(pdf_writer::TextStr("adobesucks"));
    info.producer(pdf_writer::TextStr("adobesucks pdf-engine"));
    info.finish();

    pdf.type1_font(font_reg).base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold).base_font(Name(b"Helvetica-Bold"));

    let mut page = pdf.page(page_id);
    page.parent(pages_id);
    page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT));
    page.contents(content_id);
    {
        let mut resources = page.resources();
        let mut fonts = resources.fonts();
        fonts.pair(Name(b"F1"), font_reg);
        fonts.pair(Name(b"F2"), font_bold);
    }
    page.finish();

    let mut c = Content::new();
    draw_box(
        &mut c,
        48.0,
        470.0,
        PAGE_WIDTH - 96.0,
        220.0,
        Some((0.95, 0.97, 0.99)),
        Some((0.20, 0.44, 0.72)),
        1.5,
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        18.0,
        72.0,
        646.0,
        (0.10, 0.22, 0.38),
        "PDF Portfolio Cover Sheet",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        12.0,
        72.0,
        610.0,
        (0.18, 0.20, 0.25),
        "For the best experience, open this PDF portfolio in Acrobat",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        10.5,
        72.0,
        578.0,
        (0.32, 0.36, 0.42),
        "This PDF Portfolio contains 3 embedded attachments:",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        10.0,
        88.0,
        554.0,
        (0.25, 0.29, 0.35),
        "1. 01_project_brief.pdf (2-page PDF document)",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        10.0,
        88.0,
        536.0,
        (0.25, 0.29, 0.35),
        "2. 02_technical_appendix.pdf (2-page PDF document)",
    );
    draw_text(
        &mut c,
        Name(b"F1"),
        10.0,
        88.0,
        518.0,
        (0.25, 0.29, 0.35),
        "3. notes.txt (Plain text reviewer notes)",
    );
    draw_text(
        &mut c,
        Name(b"F2"),
        10.0,
        72.0,
        490.0,
        (0.12, 0.42, 0.24),
        "Tip: Use adobesucks's Flatten Portfolio action to combine all files into a standard PDF.",
    );

    let content_bytes = c.finish();
    pdf.stream(content_id, &content_bytes);
    let cover_bytes = pdf.finish();

    // 2. Generate the 3 embedded payloads
    let pdf1_bytes = make_simple_pdf("Project Brief — Portfolio Attachment 1", 2)?;
    let pdf2_bytes = make_simple_pdf("Technical Appendix — Portfolio Attachment 2", 2)?;
    let notes_bytes = b"adobesucks Portfolio Notes\n\
=========================\n\n\
Included attachments:\n\
- 01_project_brief.pdf: Executive overview and scope.\n\
- 02_technical_appendix.pdf: Architecture diagrams and test matrix.\n\
- notes.txt: This plain text summary file.\n\n\
Flatten this portfolio with adobesucks to produce a single bookmarked PDF.\n"
        .to_vec();

    // 3. Attach /Collection and /Names /EmbeddedFiles via lopdf
    let mut doc = Document::load_mem(&cover_bytes)?;

    let add_embedded_filespec =
        |doc: &mut Document, filename: &str, desc: &str, subtype: &str, payload: &[u8]| -> PdfResult<ObjectId> {
            let compressed = flate_compress(payload)?;
            let ef_stream_dict = dictionary! {
                "Type" => "EmbeddedFile",
                "Subtype" => Object::Name(subtype.as_bytes().to_vec()),
                "Filter" => "FlateDecode",
                "Length" => compressed.len() as i64,
                "Params" => dictionary! {
                    "Size" => payload.len() as i64,
                },
            };
            let ef_stream_id = doc.add_object(Stream::new(ef_stream_dict, compressed));

            let filespec_dict = dictionary! {
                "Type" => "Filespec",
                "F" => Object::String(filename.as_bytes().to_vec(), StringFormat::Literal),
                "UF" => Object::String(filename.as_bytes().to_vec(), StringFormat::Literal),
                "Desc" => Object::String(desc.as_bytes().to_vec(), StringFormat::Literal),
                "EF" => dictionary! {
                    "F" => Object::Reference(ef_stream_id),
                    "UF" => Object::Reference(ef_stream_id),
                },
            };
            Ok(doc.add_object(filespec_dict))
        };

    let fs1 = add_embedded_filespec(
        &mut doc,
        "01_project_brief.pdf",
        "Executive Project Brief (2 pages)",
        "application/pdf",
        &pdf1_bytes,
    )?;
    let fs2 = add_embedded_filespec(
        &mut doc,
        "02_technical_appendix.pdf",
        "Technical Appendix & Architecture (2 pages)",
        "application/pdf",
        &pdf2_bytes,
    )?;
    let fs3 = add_embedded_filespec(
        &mut doc,
        "notes.txt",
        "Plain text reviewer notes",
        "text/plain",
        &notes_bytes,
    )?;

    let embedded_files_tree = doc.add_object(dictionary! {
        "Names" => Object::Array(vec![
            Object::String(b"01_project_brief.pdf".to_vec(), StringFormat::Literal),
            Object::Reference(fs1),
            Object::String(b"02_technical_appendix.pdf".to_vec(), StringFormat::Literal),
            Object::Reference(fs2),
            Object::String(b"notes.txt".to_vec(), StringFormat::Literal),
            Object::Reference(fs3),
        ]),
    });

    let names_dict = doc.add_object(dictionary! {
        "EmbeddedFiles" => Object::Reference(embedded_files_tree),
    });

    let collection_dict = dictionary! {
        "Type" => "Collection",
        "View" => "D",
        "Schema" => dictionary! {
            "Type" => "CollectionSchema",
            "Name" => dictionary! {
                "Type" => "CollectionField",
                "Subtype" => "F",
                "N" => Object::String(b"File Name".to_vec(), StringFormat::Literal),
                "O" => 1,
            },
            "Desc" => dictionary! {
                "Type" => "CollectionField",
                "Subtype" => "Desc",
                "N" => Object::String(b"Description".to_vec(), StringFormat::Literal),
                "O" => 2,
            },
        },
    };

    let catalog_id = doc.trailer.get(b"Root")?.as_reference()?;
    if let Ok(Object::Dictionary(catalog)) = doc.get_object_mut(catalog_id) {
        catalog.set("Collection", Object::Dictionary(collection_dict));
        catalog.set("Names", Object::Reference(names_dict));
    }

    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Write all 5 sample fixture PDFs into `dir` (`sample_document.pdf`,
/// `sample_form.pdf`, `sample_locked.pdf`, `sample_xfa.pdf`,
/// `sample_portfolio.pdf`) and return their paths.
pub fn write_all_fixtures(dir: &Path) -> PdfResult<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;

    let fixtures: [(&str, Vec<u8>); 5] = [
        ("sample_document.pdf", make_simple_pdf("adobesucks Sample Document", 3)?),
        ("sample_form.pdf", make_form_pdf()?),
        ("sample_locked.pdf", make_locked_pdf()?),
        ("sample_xfa.pdf", make_xfa_pdf()?),
        ("sample_portfolio.pdf", make_portfolio_pdf()?),
    ];

    let mut paths = Vec::with_capacity(fixtures.len());
    for (filename, bytes) in fixtures {
        let path = dir.join(filename);
        std::fs::write(&path, bytes)?;
        paths.push(path);
    }

    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::Document;

    #[test]
    fn test_make_simple_pdf() {
        let bytes = make_simple_pdf("Test Multi-Page Document", 3).expect("generate simple pdf");
        assert!(bytes.starts_with(b"%PDF-"));
        let doc = Document::load_mem(&bytes).expect("parse simple pdf");
        assert_eq!(doc.get_pages().len(), 3);
    }

    #[test]
    fn test_make_form_pdf() {
        let bytes = make_form_pdf().expect("generate form pdf");
        let doc = Document::load_mem(&bytes).expect("parse form pdf");
        assert_eq!(doc.get_pages().len(), 1);

        let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let catalog = doc.get_object(catalog_id).unwrap().as_dict().unwrap();
        let acroform = catalog.get(b"AcroForm").unwrap().as_dict().unwrap();
        let fields = acroform.get(b"Fields").unwrap().as_array().unwrap();
        assert_eq!(fields.len(), 10);

        let mut names = Vec::new();
        let mut signed_sigs = 0;
        let mut unsigned_sigs = 0;
        let mut dropdown_found = false;

        for f in fields {
            let fid = f.as_reference().unwrap();
            let fdict = doc.get_object(fid).unwrap().as_dict().unwrap();
            let name = String::from_utf8_lossy(fdict.get(b"T").unwrap().as_str().unwrap()).to_string();
            let ft = fdict.get(b"FT").unwrap().as_name().unwrap();
            if ft == b"Sig" {
                if let Ok(v_obj) = fdict.get(b"V") {
                    let v_id = v_obj.as_reference().unwrap();
                    let v_dict = doc.get_object(v_id).unwrap().as_dict().unwrap();
                    assert!(v_dict.get(b"ByteRange").is_ok());
                    assert!(v_dict.get(b"Contents").is_ok());
                    assert!(v_dict.get(b"Name").is_ok());
                    assert!(fdict.get(b"AP").is_ok());
                    signed_sigs += 1;
                } else {
                    unsigned_sigs += 1;
                }
            } else if ft == b"Ch" {
                let opts = fdict.get(b"Opt").unwrap().as_array().unwrap();
                assert_eq!(opts.len(), 4);
                dropdown_found = true;
            }
            names.push(name);
        }

        assert_eq!(signed_sigs, 1);
        assert_eq!(unsigned_sigs, 2);
        assert!(dropdown_found);
        assert!(names.contains(&"FullName".to_string()));
        assert!(names.contains(&"RankOrTitle".to_string()));
        assert!(names.contains(&"Department".to_string()));
        assert!(names.contains(&"Notes".to_string()));
        assert!(names.contains(&"AgreeTerms".to_string()));
        assert!(names.contains(&"OptionalNotice".to_string()));
        assert!(names.contains(&"Priority".to_string()));
        assert!(names.contains(&"ApproverSig".to_string()));
        assert!(names.contains(&"ReviewerSig".to_string()));
        assert!(names.contains(&"DirectorSig".to_string()));
    }

    #[test]
    fn test_make_locked_pdf() {
        let bytes = make_locked_pdf().expect("generate locked pdf");
        let doc = Document::load_mem(&bytes).expect("parse locked pdf");
        assert_eq!(doc.get_pages().len(), 1);

        let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let catalog = doc.get_object(catalog_id).unwrap().as_dict().unwrap();
        let perms = catalog.get(b"Perms").unwrap().as_dict().unwrap();
        assert!(perms.get(b"DocMDP").is_ok());
        assert!(perms.get(b"UR3").is_ok());

        let acroform = catalog.get(b"AcroForm").unwrap().as_dict().unwrap();
        let fields = acroform.get(b"Fields").unwrap().as_array().unwrap();

        let mut lock_count = 0;
        let mut readonly_count = 0;
        for f in fields {
            let fid = f.as_reference().unwrap();
            let fdict = doc.get_object(fid).unwrap().as_dict().unwrap();
            if let Ok(lock) = fdict.get(b"Lock") {
                let lock_dict = lock.as_dict().unwrap();
                assert_eq!(lock_dict.get(b"Action").unwrap().as_name().unwrap(), b"All");
                lock_count += 1;
            }
            let ff = fdict
                .get(b"Ff")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            if ff & 1 != 0 {
                readonly_count += 1;
            }
        }
        assert_eq!(lock_count, 1);
        assert!(readonly_count >= 5);
    }

    #[test]
    fn test_make_xfa_pdf() {
        let bytes = make_xfa_pdf().expect("generate xfa pdf");
        let doc = Document::load_mem(&bytes).expect("parse xfa pdf");
        assert_eq!(doc.get_pages().len(), 1);

        let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let catalog = doc.get_object(catalog_id).unwrap().as_dict().unwrap();
        let acroform = catalog.get(b"AcroForm").unwrap().as_dict().unwrap();
        let xfa = acroform.get(b"XFA").unwrap().as_array().unwrap();

        let mut has_template = false;
        let mut has_datasets = false;
        let mut i = 0;
        while i + 1 < xfa.len() {
            let packet_name = String::from_utf8_lossy(xfa[i].as_str().unwrap());
            let stream_id = xfa[i + 1].as_reference().unwrap();
            let stream = doc.get_object(stream_id).unwrap().as_stream().unwrap();
            let content = stream.decompressed_content().unwrap();
            let xml = String::from_utf8(content).unwrap();

            if packet_name == "template" {
                let parsed = roxmltree::Document::parse(&xml).expect("valid template XML");
                assert_eq!(parsed.root_element().tag_name().name(), "template");
                has_template = true;
            } else if packet_name == "datasets" {
                let parsed = roxmltree::Document::parse(&xml).expect("valid datasets XML");
                assert_eq!(parsed.root_element().tag_name().name(), "datasets");
                assert!(xml.contains("Jordan Taylor"));
                has_datasets = true;
            }
            i += 2;
        }
        assert!(has_template);
        assert!(has_datasets);
    }

    #[test]
    fn test_make_portfolio_pdf() {
        let bytes = make_portfolio_pdf().expect("generate portfolio pdf");
        let doc = Document::load_mem(&bytes).expect("parse portfolio pdf");
        assert_eq!(doc.get_pages().len(), 1);

        let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let catalog = doc.get_object(catalog_id).unwrap().as_dict().unwrap();
        assert!(catalog.get(b"Collection").is_ok());

        let names_id = catalog.get(b"Names").unwrap().as_reference().unwrap();
        let names_dict = doc.get_object(names_id).unwrap().as_dict().unwrap();
        let ef_tree_id = names_dict
            .get(b"EmbeddedFiles")
            .unwrap()
            .as_reference()
            .unwrap();
        let ef_tree = doc.get_object(ef_tree_id).unwrap().as_dict().unwrap();
        let ef_names = ef_tree.get(b"Names").unwrap().as_array().unwrap();
        assert_eq!(ef_names.len(), 6); // 3 pairs of (name, filespec_ref)

        let mut pdf_attachments = 0;
        let mut txt_attachments = 0;
        let mut i = 0;
        while i + 1 < ef_names.len() {
            let fname = String::from_utf8_lossy(ef_names[i].as_str().unwrap());
            let fs_id = ef_names[i + 1].as_reference().unwrap();
            let fs_dict = doc.get_object(fs_id).unwrap().as_dict().unwrap();
            let ef_dict = fs_dict.get(b"EF").unwrap().as_dict().unwrap();
            let stream_id = ef_dict.get(b"F").unwrap().as_reference().unwrap();
            let stream = doc.get_object(stream_id).unwrap().as_stream().unwrap();
            let data = stream.decompressed_content().unwrap();

            if fname.ends_with(".pdf") {
                let inner = Document::load_mem(&data).expect("embedded pdf parses cleanly");
                assert_eq!(inner.get_pages().len(), 2);
                pdf_attachments += 1;
            } else if fname == "notes.txt" {
                let text = String::from_utf8(data).unwrap();
                assert!(text.contains("adobesucks Portfolio Notes"));
                txt_attachments += 1;
            }
            i += 2;
        }
        assert_eq!(pdf_attachments, 2);
        assert_eq!(txt_attachments, 1);
    }

    #[test]
    fn test_write_all_fixtures() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "adobesucks_fixtures_test_{}",
            uuid::Uuid::new_v4()
        ));
        let paths = write_all_fixtures(&tmp_dir).expect("write all fixtures");
        assert_eq!(paths.len(), 5);
        for p in &paths {
            assert!(p.exists(), "missing fixture {:?}", p);
            let bytes = std::fs::read(p).unwrap();
            assert!(Document::load_mem(&bytes).is_ok(), "invalid PDF {:?}", p);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
