//! PDF Portfolio (`/Collection`) and embedded-file inspection & flattening.
//!
//! [`flatten_portfolio`] turns a portfolio (or any PDF with attachments) into
//! one ordinary PDF: embedded PDFs are merged page-by-page (nested portfolios
//! flattened recursively, XFA forms converted), images become one page each,
//! and text-like files are paginated onto letter pages. A bookmark per file
//! points at its first page.

use crate::pages::{as_dict_any, dict_get, dict_get_array, dict_get_dict, dict_get_name, obj_text, page_ids, resolve, winansi_bytes, MAX_DEPTH};
use crate::types::*;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use lopdf::{Dictionary, Document, Object, ObjectId};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};
use std::collections::HashSet;
use std::io::Write;

const LETTER: (f32, f32) = (612.0, 792.0);
const MAX_NESTING: usize = 8;

/// An embedded file entry found in the name tree or `/AF`.
struct Entry {
    name: String,
    filespec: Dictionary,
}

fn walk_name_tree(doc: &Document, node: &Dictionary, out: &mut Vec<(String, Object)>, seen: &mut HashSet<ObjectId>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    if let Some(names) = dict_get_array(doc, node, b"Names") {
        for pair in names.chunks(2) {
            if pair.len() == 2 {
                out.push((obj_text(doc, &pair[0]).unwrap_or_default(), pair[1].clone()));
            }
        }
    }
    if let Some(kids) = dict_get_array(doc, node, b"Kids") {
        for kid in kids {
            if let Ok(id) = kid.as_reference()
                && !seen.insert(id) {
                    continue;
                }
            if let Some(d) = as_dict_any(resolve(doc, kid)) {
                walk_name_tree(doc, d, out, seen, depth + 1);
            }
        }
    }
}

fn collect_entries(doc: &Document) -> Vec<Entry> {
    let Ok(cat) = doc.catalog() else {
        return Vec::new();
    };
    let mut raw: Vec<(String, Object)> = Vec::new();
    if let Some(tree) = dict_get_dict(doc, cat, b"Names").and_then(|n| dict_get_dict(doc, n, b"EmbeddedFiles")) {
        walk_name_tree(doc, tree, &mut raw, &mut HashSet::new(), 0);
    }
    if let Some(af) = dict_get_array(doc, cat, b"AF") {
        for f in af {
            raw.push((String::new(), f.clone()));
        }
    }
    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();
    let mut out = Vec::new();
    for (i, (key, obj)) in raw.into_iter().enumerate() {
        if let Ok(id) = obj.as_reference()
            && !seen_ids.insert(id) {
                continue;
            }
        let Some(fs) = as_dict_any(resolve(doc, &obj)) else { continue };
        if dict_get_dict(doc, fs, b"EF").is_none() {
            continue;
        }
        let name = dict_get(doc, fs, b"UF")
            .and_then(|o| obj_text(doc, o))
            .or_else(|| dict_get(doc, fs, b"F").and_then(|o| obj_text(doc, o)))
            .filter(|s| !s.is_empty())
            .or_else(|| (!key.is_empty()).then(|| key.clone()))
            .unwrap_or_else(|| format!("attachment_{}", i + 1));
        // The same file may be listed in both /EmbeddedFiles and /AF directly.
        if obj.as_reference().is_err() && !seen_names.insert(name.clone()) {
            continue;
        }
        seen_names.insert(name.clone());
        out.push(Entry { name, filespec: fs.clone() });
    }
    out
}

fn ef_stream<'a>(doc: &'a Document, fs: &'a Dictionary) -> Option<&'a lopdf::Stream> {
    let ef = dict_get_dict(doc, fs, b"EF")?;
    let obj = dict_get(doc, ef, b"UF").or_else(|| dict_get(doc, ef, b"F"))?;
    match obj {
        Object::Stream(s) => Some(s),
        _ => None,
    }
}

fn entry_bytes(doc: &Document, e: &Entry) -> PdfResult<Vec<u8>> {
    let s = ef_stream(doc, &e.filespec).ok_or_else(|| PdfError::Portfolio(format!("'{}' has no embedded stream", e.name)))?;
    if s.dict.has(b"Filter") {
        s.decompressed_content().map_err(|err| PdfError::Portfolio(format!("cannot decode '{}': {err}", e.name)))
    } else {
        Ok(s.content.clone())
    }
}

fn looks_like_pdf(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.windows(5).any(|w| w == b"%PDF-")
}

fn mime_of(doc: &Document, e: &Entry) -> Option<String> {
    let s = ef_stream(doc, &e.filespec)?;
    dict_get_name(doc, &s.dict, b"Subtype").map(|n| String::from_utf8_lossy(&n).replace("#2F", "/").replace("#2f", "/"))
}

/// Detect a portfolio and list its embedded files.
pub fn inspect_portfolio(doc: &Document) -> PortfolioInfo {
    let has_collection = doc.catalog().ok().and_then(|c| dict_get(doc, c, b"Collection")).is_some();
    let embedded_files = collect_entries(doc)
        .iter()
        .map(|e| {
            let bytes = entry_bytes(doc, e).unwrap_or_default();
            EmbeddedFileInfo {
                name: e.name.clone(),
                description: dict_get(doc, &e.filespec, b"Desc").and_then(|o| obj_text(doc, o)),
                mime_type: mime_of(doc, e),
                size_bytes: bytes.len(),
                is_pdf: looks_like_pdf(&bytes),
            }
        })
        .collect();
    PortfolioInfo { is_portfolio: has_collection, has_collection_dict: has_collection, embedded_files }
}

/// Extract the decoded bytes of the embedded file with the given name.
pub fn extract_embedded_file(doc: &Document, name: &str) -> PdfResult<Vec<u8>> {
    let entries = collect_entries(doc);
    let e = entries
        .iter()
        .find(|e| e.name == name)
        .ok_or_else(|| PdfError::Portfolio(format!("embedded file '{name}' not found")))?;
    entry_bytes(doc, e)
}

// ---------------------------------------------------------------------------
// Page generation for non-PDF attachments
// ---------------------------------------------------------------------------

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    // Writing into a Vec cannot fail.
    let _ = enc.write_all(data);
    enc.finish().unwrap_or_default()
}

/// One letter page (orientation matching the image) showing the image scaled
/// to fit inside half-inch margins (never upscaled).
fn image_to_pdf(bytes: &[u8]) -> PdfResult<Vec<u8>> {
    let format = image::guess_format(bytes).map_err(|e| PdfError::Portfolio(format!("unknown image format: {e}")))?;
    let img = image::load_from_memory(bytes).map_err(|e| PdfError::Portfolio(format!("cannot decode image: {e}")))?;
    let (pw, ph) = (img.width(), img.height());
    if pw == 0 || ph == 0 {
        return Err(PdfError::Portfolio("empty image".into()));
    }
    let (page_w, page_h) = if pw > ph { (LETTER.1, LETTER.0) } else { LETTER };
    let margin = 36.0;
    let fit = ((page_w - 2.0 * margin) / pw as f32).min((page_h - 2.0 * margin) / ph as f32).min(1.0);
    let (dw, dh) = (pw as f32 * fit, ph as f32 * fit);
    let (dx, dy) = ((page_w - dw) / 2.0, (page_h - dh) / 2.0);

    let mut pdf = Pdf::new();
    let (cat, tree, page, content, im, smask) = (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4), Ref::new(5), Ref::new(6));
    pdf.catalog(cat).pages(tree);
    pdf.pages(tree).kids([page]).count(1);

    let color = img.color();
    let passthrough_jpeg = format == image::ImageFormat::Jpeg && matches!(color, image::ColorType::Rgb8 | image::ColorType::L8);
    let mut has_smask = false;
    let data = if passthrough_jpeg {
        bytes.to_vec()
    } else if matches!(color, image::ColorType::L8 | image::ColorType::L16) {
        zlib(img.to_luma8().as_raw())
    } else {
        let rgba = img.to_rgba8();
        let rgb: Vec<u8> = rgba.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        if color.has_alpha() && rgba.pixels().any(|p| p[3] != 255) {
            has_smask = true;
            let alpha: Vec<u8> = rgba.pixels().map(|p| p[3]).collect();
            let alpha = zlib(&alpha);
            let mut m = pdf.image_xobject(smask, &alpha);
            m.filter(Filter::FlateDecode);
            m.width(pw as i32);
            m.height(ph as i32);
            m.bits_per_component(8);
            m.color_space().device_gray();
            m.finish();
        }
        zlib(&rgb)
    };
    let gray = matches!(color, image::ColorType::L8 | image::ColorType::L16);
    let mut x = pdf.image_xobject(im, &data);
    x.filter(if passthrough_jpeg { Filter::DctDecode } else { Filter::FlateDecode });
    x.width(pw as i32);
    x.height(ph as i32);
    x.bits_per_component(8);
    if gray {
        x.color_space().device_gray();
    } else {
        x.color_space().device_rgb();
    }
    if has_smask {
        x.s_mask(smask);
    }
    x.finish();

    let mut p = pdf.page(page);
    p.parent(tree).media_box(Rect::new(0.0, 0.0, page_w, page_h)).contents(content);
    p.resources().x_objects().pair(Name(b"Im0"), im);
    p.finish();
    let mut c = Content::new();
    c.save_state().transform([dw, 0.0, 0.0, dh, dx, dy]).x_object(Name(b"Im0")).restore_state();
    pdf.stream(content, &c.finish());
    Ok(pdf.finish())
}

fn is_text_like(name: &str, mime: Option<&str>, bytes: &[u8]) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext_text = [".txt", ".csv", ".tsv", ".xml", ".json", ".md", ".log", ".ini", ".yaml", ".yml", ".html", ".htm"]
        .iter()
        .any(|e| lower.ends_with(e));
    let mime_text = mime
        .map(|m| m.starts_with("text/") || matches!(m, "application/json" | "application/xml" | "application/csv"))
        .unwrap_or(false);
    let valid_utf8 = std::str::from_utf8(bytes).map(|s| !s.contains('\0')).unwrap_or(false);
    valid_utf8 && (ext_text || mime_text || !bytes.is_empty())
}

/// Paginate text onto letter pages in 9pt Courier with a filename header.
fn text_to_pdf(title: &str, text: &str) -> Vec<u8> {
    const SIZE: f32 = 9.0;
    const LEAD: f32 = 11.5;
    const MARGIN: f32 = 54.0;
    let max_chars = ((LETTER.0 - 2.0 * MARGIN) / (SIZE * 0.6)).floor() as usize;
    let mut lines: Vec<String> = Vec::new();
    for raw in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let line = raw.replace('\t', "    ");
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        for chunk in chars.chunks(max_chars.max(1)) {
            lines.push(chunk.iter().collect());
        }
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) && lines.len() > 1 {
        lines.pop();
    }
    let body_top = LETTER.1 - MARGIN - 22.0;
    let per_page = (((body_top - MARGIN) / LEAD).floor() as usize).max(1);
    let chunks: Vec<&[String]> = lines.chunks(per_page).collect();
    let n = chunks.len().max(1);

    let mut pdf = Pdf::new();
    let (cat, tree, mono, bold) = (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4));
    let page_refs: Vec<Ref> = (0..n).map(|i| Ref::new(5 + 2 * i as i32)).collect();
    pdf.catalog(cat).pages(tree);
    pdf.pages(tree).kids(page_refs.iter().copied()).count(n as i32);
    pdf.type1_font(mono).base_font(Name(b"Courier")).encoding_predefined(Name(b"WinAnsiEncoding"));
    pdf.type1_font(bold).base_font(Name(b"Helvetica-Bold")).encoding_predefined(Name(b"WinAnsiEncoding"));
    let empty: Vec<String> = Vec::new();
    for (i, &page_ref) in page_refs.iter().enumerate() {
        let body = chunks.get(i).copied().unwrap_or(&empty[..]);
        let content_id = Ref::new(6 + 2 * i as i32);
        let mut p = pdf.page(page_ref);
        p.parent(tree).media_box(Rect::new(0.0, 0.0, LETTER.0, LETTER.1)).contents(content_id);
        {
            let mut res = p.resources();
            let mut fonts = res.fonts();
            fonts.pair(Name(b"F1"), mono);
            fonts.pair(Name(b"F2"), bold);
        }
        p.finish();
        let mut c = Content::new();
        let header = if n > 1 { format!("{title}  ({}/{n})", i + 1) } else { title.to_string() };
        c.begin_text().set_font(Name(b"F2"), 11.0).set_fill_rgb(0.15, 0.2, 0.3);
        c.next_line(MARGIN, LETTER.1 - MARGIN).show(Str(&winansi_bytes(&header))).end_text();
        c.set_stroke_rgb(0.7, 0.7, 0.75).set_line_width(0.5);
        c.move_to(MARGIN, LETTER.1 - MARGIN - 8.0).line_to(LETTER.0 - MARGIN, LETTER.1 - MARGIN - 8.0).stroke();
        c.begin_text().set_font(Name(b"F1"), SIZE).set_fill_rgb(0.0, 0.0, 0.0).set_leading(LEAD);
        c.next_line(MARGIN, body_top);
        for line in body {
            c.show(Str(&winansi_bytes(line)));
            c.next_line_using_leading();
        }
        c.end_text();
        pdf.stream(content_id, &c.finish());
    }
    pdf.finish()
}

// ---------------------------------------------------------------------------
// Flattening
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Mark {
    title: String,
    page: usize,
    children: Vec<Mark>,
}

/// Remove portfolio / attachment structures from a host document so its pages
/// can be merged cleanly.
fn strip_attachment_structures(doc: &mut Document) {
    if let Ok(cat) = doc.catalog_mut() {
        cat.remove(b"Collection");
        cat.remove(b"AF");
        cat.remove(b"Names");
    }
}

fn load_pdf(bytes: &[u8]) -> PdfResult<Document> {
    let mut d = Document::load_mem(bytes)?;
    if d.is_encrypted() {
        crate::security::strip_all_restrictions(&mut d)?;
    }
    if d.get_pages().is_empty() {
        return Err(PdfError::Portfolio("embedded PDF has no pages".into()));
    }
    Ok(d)
}

fn has_attachments(doc: &Document) -> bool {
    !collect_entries(doc).is_empty()
}

fn flatten_inner(doc: &Document, opts: &PortfolioFlattenOptions, depth: usize, report: &mut PortfolioFlattenReport) -> PdfResult<(Vec<Document>, Vec<Mark>)> {
    let entries = collect_entries(doc);
    let has_collection = doc.catalog().ok().and_then(|c| dict_get(doc, c, b"Collection")).is_some();
    let host_pages = doc.get_pages().len();
    let mut docs: Vec<Document> = Vec::new();
    let mut marks: Vec<Mark> = Vec::new();
    let mut page_cursor = 0usize;

    // Host pages: a 1-page portfolio host is the generic Adobe cover sheet.
    let is_generic_cover = has_collection && host_pages == 1;
    let include_host = host_pages > 0 && (!opts.skip_cover_sheet || !is_generic_cover || entries.is_empty());
    if include_host {
        let mut host = doc.clone();
        strip_attachment_structures(&mut host);
        if let Ok(acro) = host.catalog_mut() {
            acro.remove(b"Outlines");
        }
        let title = if has_collection { "Cover Sheet".to_string() } else { "Main Document".to_string() };
        marks.push(Mark { title, page: 0, children: Vec::new() });
        page_cursor += host_pages;
        docs.push(host);
    }

    for e in &entries {
        let bytes = match entry_bytes(doc, e) {
            Ok(b) => b,
            Err(err) => {
                report.skipped_files.push(e.name.clone());
                report.warnings.push(err.to_string());
                continue;
            }
        };
        let mime = mime_of(doc, e);
        let mut children = Vec::new();
        let produced: PdfResult<Document> = if looks_like_pdf(&bytes) {
            load_pdf(&bytes).and_then(|sub| {
                let xfa = crate::xfa::inspect_xfa(&sub);
                if opts.recursive && has_attachments(&sub) && depth < MAX_NESTING {
                    let (sub_docs, sub_marks) = flatten_inner(&sub, opts, depth + 1, report)?;
                    children = sub_marks;
                    if sub_docs.is_empty() {
                        return Err(PdfError::Portfolio("nested portfolio is empty".into()));
                    }
                    crate::pages::merge_documents(&sub_docs)
                } else if opts.convert_embedded_xfa && xfa.is_xfa {
                    let (out, xr) = crate::xfa::convert_xfa_to_standard_pdf(&sub)?;
                    report.warnings.extend(xr.warnings.into_iter().map(|w| format!("{}: {w}", e.name)));
                    load_pdf(&out)
                } else {
                    let mut sub = sub;
                    if opts.recursive && depth >= MAX_NESTING && has_attachments(&sub) {
                        report.warnings.push(format!("{}: nesting too deep; attachments ignored", e.name));
                    }
                    strip_attachment_structures(&mut sub);
                    Ok(sub)
                }
            })
        } else if image::guess_format(&bytes).is_ok()
            || mime.as_deref().map(|m| m.starts_with("image/")).unwrap_or(false)
        {
            image_to_pdf(&bytes).and_then(|b| load_pdf(&b))
        } else if is_text_like(&e.name, mime.as_deref(), &bytes) {
            load_pdf(&text_to_pdf(&e.name, &String::from_utf8_lossy(&bytes)))
        } else {
            Err(PdfError::Portfolio(format!(
                "unsupported attachment type ({})",
                mime.as_deref().unwrap_or("unknown")
            )))
        };
        match produced {
            Ok(d) => {
                let n = d.get_pages().len();
                for c in &mut children {
                    offset_marks(c, page_cursor);
                }
                marks.push(Mark { title: e.name.clone(), page: page_cursor, children });
                page_cursor += n;
                docs.push(d);
                report.files_flattened += 1;
            }
            Err(err) => {
                report.skipped_files.push(e.name.clone());
                report.warnings.push(format!("Skipped '{}': {err}", e.name));
            }
        }
    }
    Ok((docs, marks))
}

fn offset_marks(m: &mut Mark, by: usize) {
    m.page += by;
    for c in &mut m.children {
        offset_marks(c, by);
    }
}

fn count_marks(marks: &[Mark]) -> usize {
    marks.iter().map(|m| 1 + count_marks(&m.children)).sum()
}

/// Write `marks` as outline items under `parent`; returns (first, last) ids.
fn write_marks(doc: &mut Document, marks: &[Mark], parent: ObjectId, pages: &[ObjectId]) -> Option<(ObjectId, ObjectId)> {
    let ids: Vec<ObjectId> = marks.iter().map(|_| doc.new_object_id()).collect();
    for (i, m) in marks.iter().enumerate() {
        let mut item = Dictionary::new();
        item.set("Title", lopdf::text_string(&m.title));
        item.set("Parent", Object::Reference(parent));
        let page = pages.get(m.page).or(pages.last()).copied();
        if let Some(p) = page {
            item.set("Dest", Object::Array(vec![Object::Reference(p), Object::Name(b"Fit".to_vec())]));
        }
        if i > 0 {
            item.set("Prev", Object::Reference(ids[i - 1]));
        }
        if i + 1 < ids.len() {
            item.set("Next", Object::Reference(ids[i + 1]));
        }
        doc.objects.insert(ids[i], Object::Dictionary(item));
        if let Some((first, last)) = write_marks(doc, &m.children, ids[i], pages)
            && let Ok(d) = doc.get_dictionary_mut(ids[i]) {
                d.set("First", Object::Reference(first));
                d.set("Last", Object::Reference(last));
                d.set("Count", count_marks(&m.children) as i64);
            }
    }
    Some((*ids.first()?, *ids.last()?))
}

fn add_outlines(doc: &mut Document, marks: &[Mark]) -> PdfResult<usize> {
    if marks.is_empty() {
        return Ok(0);
    }
    let pages = page_ids(doc);
    let root_id = doc.new_object_id();
    let mut root = Dictionary::new();
    root.set("Type", Object::Name(b"Outlines".to_vec()));
    if let Some((first, last)) = write_marks(doc, marks, root_id, &pages) {
        root.set("First", Object::Reference(first));
        root.set("Last", Object::Reference(last));
    }
    let total = count_marks(marks);
    root.set("Count", total as i64);
    doc.objects.insert(root_id, Object::Dictionary(root));
    let cat = doc.catalog_mut()?;
    cat.set("Outlines", Object::Reference(root_id));
    cat.set("PageMode", Object::Name(b"UseOutlines".to_vec()));
    Ok(total)
}

/// Flatten a portfolio (or any PDF with embedded files) into a single PDF.
pub fn flatten_portfolio(doc: &Document, opts: &PortfolioFlattenOptions) -> PdfResult<(Vec<u8>, PortfolioFlattenReport)> {
    let mut report = PortfolioFlattenReport::default();
    let (docs, marks) = flatten_inner(doc, opts, 0, &mut report)?;
    if docs.is_empty() {
        return Err(PdfError::Portfolio("portfolio contains no flattenable content".into()));
    }
    let mut merged = crate::pages::merge_documents(&docs)?;
    report.total_pages = merged.get_pages().len();
    if opts.add_bookmarks {
        report.bookmarks_created = add_outlines(&mut merged, &marks)?;
    }
    let mut bytes = Vec::new();
    merged.save_to(&mut bytes)?;
    Ok((bytes, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use lopdf::{dictionary, Stream, StringFormat};

    fn portfolio() -> Document {
        Document::load_mem(&fixtures::make_portfolio_pdf().unwrap()).unwrap()
    }

    /// Build a host document with the given attachments in `/EmbeddedFiles`
    /// (split in order across two `/Kids` leaves) and optionally a `/Collection`.
    fn host_with(files: &[(&str, &str, &[u8])], collection: bool, host_pages: usize) -> Document {
        let texts: Vec<String> = (0..host_pages).map(|i| format!("Host page {}", i + 1)).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let mut doc = crate::pages::test_util::make_doc(&refs);
        let mut leaves: Vec<Vec<Object>> = vec![Vec::new(), Vec::new()];
        for (i, (name, mime, data)) in files.iter().enumerate() {
            let sid = doc.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile", "Subtype" => Object::Name(mime.as_bytes().to_vec()) }, data.to_vec()));
            let fs = doc.add_object(dictionary! {
                "Type" => "Filespec",
                "F" => Object::String(name.as_bytes().to_vec(), StringFormat::Literal),
                "EF" => dictionary! { "F" => Object::Reference(sid) },
            });
            let leaf = usize::from(i >= files.len().div_ceil(2));
            leaves[leaf].push(Object::String(name.as_bytes().to_vec(), StringFormat::Literal));
            leaves[leaf].push(Object::Reference(fs));
        }
        let kids: Vec<Object> = leaves.into_iter().map(|l| Object::Reference(doc.add_object(dictionary! { "Names" => l }))).collect();
        let tree = doc.add_object(dictionary! { "Kids" => kids });
        let cat = doc.catalog_mut().unwrap();
        cat.set("Names", dictionary! { "EmbeddedFiles" => Object::Reference(tree) });
        if collection {
            cat.set("Collection", dictionary! { "Type" => "Collection" });
        }
        doc
    }

    fn png_bytes(w: u32, h: u32, alpha: bool) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        if alpha {
            let img = image::RgbaImage::from_fn(w, h, |x, _| image::Rgba([255, 0, 0, if x < w / 2 { 255 } else { 0 }]));
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        } else {
            let img = image::RgbImage::from_fn(w, h, |_, _| image::Rgb([0, 0, 255]));
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        }
        out.into_inner()
    }

    fn jpeg_bytes(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(w, h, |_, _| image::Rgb([10, 200, 10])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    #[test]
    fn inspects_fixture() {
        let info = inspect_portfolio(&portfolio());
        assert!(info.is_portfolio && info.has_collection_dict);
        let names: Vec<_> = info.embedded_files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["01_project_brief.pdf", "02_technical_appendix.pdf", "notes.txt"]);
        assert!(info.embedded_files[0].is_pdf && !info.embedded_files[2].is_pdf);
        assert_eq!(info.embedded_files[2].mime_type.as_deref(), Some("text/plain"));
        assert_eq!(info.embedded_files[0].description.as_deref(), Some("Executive Project Brief (2 pages)"));
        assert!(info.embedded_files.iter().all(|f| f.size_bytes > 0));
    }

    #[test]
    fn non_portfolio() {
        let doc = Document::load_mem(&fixtures::make_form_pdf().unwrap()).unwrap();
        let info = inspect_portfolio(&doc);
        assert!(!info.is_portfolio && info.embedded_files.is_empty());
        assert!(extract_embedded_file(&doc, "x").is_err());
        // No attachments: flattening yields the host pages unchanged.
        let (bytes, report) = flatten_portfolio(&doc, &Default::default()).unwrap();
        assert_eq!(report.total_pages, 1);
        assert_eq!(report.files_flattened, 0);
        assert!(Document::load_mem(&bytes).is_ok());
    }

    #[test]
    fn extracts_embedded_file() {
        let doc = portfolio();
        let notes = extract_embedded_file(&doc, "notes.txt").unwrap();
        assert!(String::from_utf8(notes).unwrap().starts_with("adobesucks Portfolio Notes"));
        let pdf = extract_embedded_file(&doc, "01_project_brief.pdf").unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(matches!(extract_embedded_file(&doc, "missing.bin"), Err(PdfError::Portfolio(_))));
    }

    #[test]
    fn flattens_fixture_skipping_cover() {
        let (bytes, report) = flatten_portfolio(&portfolio(), &Default::default()).unwrap();
        assert_eq!(report.files_flattened, 3);
        assert!(report.skipped_files.is_empty());
        assert_eq!(report.total_pages, 5); // 2 + 2 + 1 text page
        assert_eq!(report.bookmarks_created, 3);
        let out = Document::load_mem(&bytes).unwrap();
        assert!(!inspect_portfolio(&out).has_collection_dict);
        assert!(inspect_portfolio(&out).embedded_files.is_empty());
        let outline = crate::pages::extract_outline(&out);
        let got: Vec<_> = outline.iter().map(|o| (o.title.as_str(), o.page_index)).collect();
        assert_eq!(
            got,
            vec![("01_project_brief.pdf", Some(0)), ("02_technical_appendix.pdf", Some(2)), ("notes.txt", Some(4))]
        );
        let text = crate::text::extract_page_text(&out, 4).unwrap();
        assert!(text.contains("adobesucks Portfolio Notes"), "{text}");
    }

    #[test]
    fn flattens_fixture_with_cover_and_no_bookmarks() {
        let opts = PortfolioFlattenOptions { skip_cover_sheet: false, add_bookmarks: false, ..Default::default() };
        let (bytes, report) = flatten_portfolio(&portfolio(), &opts).unwrap();
        assert_eq!(report.total_pages, 6);
        assert_eq!(report.bookmarks_created, 0);
        let out = Document::load_mem(&bytes).unwrap();
        assert!(crate::pages::extract_outline(&out).is_empty());
        assert!(crate::text::extract_page_text(&out, 0).unwrap().contains("Cover Sheet"));
    }

    #[test]
    fn images_text_and_unsupported() {
        let png = png_bytes(40, 20, true);
        let jpg = jpeg_bytes(30, 60);
        let long_text: String = (0..150).map(|i| format!("row {i},value\t{}\n", "x".repeat(i % 120))).collect();
        let doc = host_with(
            &[
                ("photo.png", "image/png", &png),
                ("scan.jpg", "image/jpeg", &jpg),
                ("data.csv", "text/csv", long_text.as_bytes()),
                ("blob.bin", "application/octet-stream", &[0u8, 159, 146, 150, 0, 1]),
            ],
            false,
            1,
        );
        let (bytes, report) = flatten_portfolio(&doc, &Default::default()).unwrap();
        assert_eq!(report.files_flattened, 3);
        assert_eq!(report.skipped_files, vec!["blob.bin".to_string()]);
        let out = Document::load_mem(&bytes).unwrap();
        let infos = crate::pages::list_page_infos(&out);
        // Host page kept (not a /Collection cover), landscape png page, portrait jpeg page,
        // and 4 text pages (150 rows + 41 wrapped continuation lines at 57 lines/page).
        assert_eq!(report.total_pages, 1 + 1 + 1 + 4);
        assert_eq!((infos[1].width_pt, infos[1].height_pt), (792.0, 612.0));
        assert_eq!((infos[2].width_pt, infos[2].height_pt), (612.0, 792.0));
        let marks = crate::pages::extract_outline(&out);
        assert_eq!(marks[0].title, "Main Document");
        assert_eq!(marks.iter().find(|m| m.title == "data.csv").unwrap().page_index, Some(3));
        // Rendering the image pages works and shows the image colours.
        let r = crate::render::render_page_from_bytes(&bytes, 2, 0.5).unwrap();
        assert!(r.rgba.chunks(4).any(|p| p[1] > 150 && p[0] < 80));
        let r = crate::render::render_page_from_bytes(&bytes, 1, 1.0).unwrap();
        assert!(r.rgba.chunks(4).any(|p| p[0] > 200 && p[1] < 80));
        // The transparent half shows the white page through the soft mask.
        let row = (r.height / 2) as usize;
        let at = |x: u32| &r.rgba[(row * r.width as usize + x as usize) * 4..][..3];
        let cx = r.width / 2;
        assert!(at(cx - 10)[1] < 80 && at(cx + 10).iter().all(|&c| c > 240));
        let t = crate::text::extract_page_text(&out, 6).unwrap();
        assert!(t.contains("row 149"), "{t}");
    }

    #[test]
    fn nested_portfolio_and_embedded_xfa() {
        let inner = fixtures::make_portfolio_pdf().unwrap();
        let xfa = fixtures::make_xfa_pdf().unwrap();
        let doc = host_with(&[("inner_portfolio.pdf", "application/pdf", &inner), ("form.pdf", "application/pdf", &xfa)], true, 1);

        let (bytes, report) = flatten_portfolio(&doc, &Default::default()).unwrap();
        // Outer: 2 files + inner's 3 files.
        assert_eq!(report.files_flattened, 5);
        assert_eq!(report.total_pages, 5 + 1);
        assert_eq!(report.bookmarks_created, 2 + 3);
        let out = Document::load_mem(&bytes).unwrap();
        let marks = crate::pages::extract_outline(&out);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].children.len(), 3);
        assert_eq!(marks[0].children[2].page_index, Some(4));
        assert_eq!(marks[1].page_index, Some(5));
        // XFA was converted: no /XFA, fields from template present.
        assert!(!String::from_utf8_lossy(&bytes).contains("/XFA"));
        let fields = crate::forms::extract_form_fields(&out);
        assert!(fields.iter().any(|f| f.name == "FullName" && f.value.as_deref() == Some("Jordan Taylor")));

        // Non-recursive & no XFA conversion keeps the inner cover and the "Please wait" page.
        let opts = PortfolioFlattenOptions { recursive: false, convert_embedded_xfa: false, ..Default::default() };
        let (bytes, report) = flatten_portfolio(&doc, &opts).unwrap();
        assert_eq!(report.total_pages, 2);
        let out = Document::load_mem(&bytes).unwrap();
        assert!(crate::text::extract_page_text(&out, 1).unwrap().contains("Please wait"));
    }

    #[test]
    fn associated_files_are_found() {
        let mut doc = crate::pages::test_util::make_doc(&["host"]);
        let sid = doc.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, b"hello af".to_vec()));
        let fs = doc.add_object(dictionary! {
            "Type" => "Filespec",
            "UF" => lopdf::text_string("readme.txt"),
            "Desc" => lopdf::text_string("Associated"),
            "EF" => dictionary! { "UF" => Object::Reference(sid) },
        });
        doc.catalog_mut().unwrap().set("AF", Object::Array(vec![Object::Reference(fs)]));
        let info = inspect_portfolio(&doc);
        assert!(!info.is_portfolio);
        assert_eq!(info.embedded_files.len(), 1);
        assert_eq!(info.embedded_files[0].name, "readme.txt");
        assert_eq!(extract_embedded_file(&doc, "readme.txt").unwrap(), b"hello af");
    }

    #[test]
    fn empty_collection_errors_only_without_pages() {
        let doc = host_with(&[("bad.bin", "application/octet-stream", &[0u8, 0xff, 0xfe])], true, 1);
        // Cover sheet is skipped and the only attachment is unsupported → nothing left.
        assert!(matches!(flatten_portfolio(&doc, &Default::default()), Err(PdfError::Portfolio(_))));
        let opts = PortfolioFlattenOptions { skip_cover_sheet: false, ..Default::default() };
        let (_, report) = flatten_portfolio(&doc, &opts).unwrap();
        assert_eq!(report.total_pages, 1);
        assert_eq!(report.skipped_files, vec!["bad.bin".to_string()]);
    }
}
