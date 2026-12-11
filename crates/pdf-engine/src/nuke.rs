use crate::types::*;
use crate::PdfDocument;
use std::path::Path;

pub fn nuke_pdf_bytes(_bytes: &[u8], _source_path: Option<&Path>, _opts: &NukeOptions) -> PdfResult<(Vec<u8>, NukeReport)> {
    Err(PdfError::Nuke("Not yet implemented".into()))
}

pub fn nuke_pdf_file(input: &Path, opts: &NukeOptions) -> PdfResult<NukeReport> {
    let bytes = std::fs::read(input)?;
    let (out_bytes, mut report) = nuke_pdf_bytes(&bytes, Some(input), opts)?;
    let out_path = opts.output_path.clone().unwrap_or_else(|| {
        let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
        let parent = input.parent().unwrap_or_else(|| Path::new("."));
        parent.join(format!("{stem}_nuked.pdf"))
    });
    std::fs::write(&out_path, out_bytes)?;
    report.output_path = Some(out_path);
    Ok(report)
}

pub fn nuke_document(doc: &PdfDocument, opts: &NukeOptions) -> PdfResult<(PdfDocument, NukeReport)> {
    let (bytes, report) = nuke_pdf_bytes(&doc.raw_bytes, doc.source_path.as_deref(), opts)?;
    let new_doc = PdfDocument::from_bytes(bytes)?;
    Ok((new_doc, report))
}
