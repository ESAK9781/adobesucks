use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PDF parse/write error: {0}")]
    Lopdf(#[from] lopdf::Error),
    #[error("Render error: {0}")]
    Render(String),
    #[error("Invalid page index {0} (document has {1} pages)")]
    InvalidPage(usize, usize),
    #[error("XFA error: {0}")]
    Xfa(String),
    #[error("Portfolio error: {0}")]
    Portfolio(String),
    #[error("Nuke pipeline error: {0}")]
    Nuke(String),
    #[error("Security error: {0}")]
    Security(String),
    #[error("Other error: {0}")]
    Other(String),
}

pub type PdfResult<T> = Result<T, PdfError>;

/// Rectangle in PDF user space (origin at bottom-left, units in points 1/72 inch).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PdfRect {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl PdfRect {
    pub fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self {
            x1: x1.min(x2),
            y1: y1.min(y2),
            x2: x1.max(x2),
            y2: y1.max(y2),
        }
    }

    pub fn width(&self) -> f32 {
        (self.x2 - self.x1).abs()
    }

    pub fn height(&self) -> f32 {
        (self.y2 - self.y1).abs()
    }

    pub fn to_array(&self) -> [f32; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }
}

/// Rendered RGBA image buffer for a page or thumbnail.
#[derive(Debug, Clone)]
pub struct RenderedPage {
    pub page_index: usize,
    pub width: u32,
    pub height: u32,
    /// Premultiplied or straight RGBA8 pixels (length = width * height * 4).
    pub rgba: Vec<u8>,
    pub scale: f32,
    pub page_width_pt: f32,
    pub page_height_pt: f32,
}

/// Basic metadata about a PDF page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageInfo {
    pub index: usize,
    /// Unrotated crop-box width.
    pub width_pt: f32,
    /// Unrotated crop-box height.
    pub height_pt: f32,
    pub rotation: i32,
    /// Lower-left corner of the crop box in PDF user space.
    #[serde(default)]
    pub origin_x: f32,
    #[serde(default)]
    pub origin_y: f32,
}

impl PageInfo {
    /// Displayed page size in points (crop box with `/Rotate` applied).
    pub fn display_size(&self) -> (f32, f32) {
        if self.rotation.rem_euclid(180) == 90 {
            (self.height_pt, self.width_pt)
        } else {
            (self.width_pt, self.height_pt)
        }
    }

    /// PDF user-space point -> displayed-page point (points, origin top-left, y down).
    pub fn pdf_to_display(&self, x: f32, y: f32) -> (f32, f32) {
        let (w, h) = (self.width_pt, self.height_pt);
        let (u, v) = (x - self.origin_x, h - (y - self.origin_y));
        match self.rotation.rem_euclid(360) {
            90 => (h - v, u),
            180 => (w - u, h - v),
            270 => (v, w - u),
            _ => (u, v),
        }
    }

    /// Inverse of [`PageInfo::pdf_to_display`].
    pub fn display_to_pdf(&self, dx: f32, dy: f32) -> (f32, f32) {
        let (w, h) = (self.width_pt, self.height_pt);
        let (u, v) = match self.rotation.rem_euclid(360) {
            90 => (dy, h - dx),
            180 => (w - dx, h - dy),
            270 => (w - dy, dx),
            _ => (dx, dy),
        };
        (u + self.origin_x, (h - v) + self.origin_y)
    }

    /// PDF rect -> displayed rect `(left, top, width, height)` in points.
    pub fn pdf_rect_to_display(&self, r: PdfRect) -> (f32, f32, f32, f32) {
        let (ax, ay) = self.pdf_to_display(r.x1, r.y1);
        let (bx, by) = self.pdf_to_display(r.x2, r.y2);
        (ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
    }

    /// Displayed rect `(left, top, width, height)` in points -> PDF rect.
    pub fn display_rect_to_pdf(&self, left: f32, top: f32, w: f32, h: f32) -> PdfRect {
        let (ax, ay) = self.display_to_pdf(left, top);
        let (bx, by) = self.display_to_pdf(left + w, top + h);
        PdfRect::new(ax.min(bx), ay.min(by), ax.max(bx), ay.max(by))
    }
}

/// Document-level metadata & health diagnostics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocumentMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub creation_date: Option<String>,
    pub mod_date: Option<String>,
    pub pdf_version: String,
    pub page_count: usize,
    pub file_size_bytes: u64,
}

/// Bookmark / Outline tree item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlineItem {
    pub title: String,
    pub page_index: Option<usize>,
    pub children: Vec<OutlineItem>,
}

/// Text search match on a page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchMatch {
    pub page_index: usize,
    pub char_offset: usize,
    pub length: usize,
    pub snippet: String,
    pub rect: Option<PdfRect>,
}

/// Security restriction diagnostics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecurityReport {
    pub is_encrypted: bool,
    pub encryption_algorithm: Option<String>,
    pub has_owner_restrictions: bool,
    pub has_doc_mdp_lock: bool,
    pub has_usage_rights_drm: bool,
    pub has_field_mdp_locks: bool,
    pub locked_signature_fields: Vec<String>,
    pub readonly_form_fields: usize,
    pub permissions_raw: Option<i64>,
    pub can_print: bool,
    pub can_modify: bool,
    pub can_copy: bool,
    pub can_annotate: bool,
    pub can_fill_forms: bool,
}

impl SecurityReport {
    pub fn has_any_restrictions(&self) -> bool {
        self.is_encrypted
            || self.has_owner_restrictions
            || self.has_doc_mdp_lock
            || self.has_usage_rights_drm
            || self.has_field_mdp_locks
            || !self.locked_signature_fields.is_empty()
            || self.readonly_form_fields > 0
    }
}

/// Report returned after stripping restrictions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StripReport {
    pub removed_encryption: bool,
    pub removed_perms_dict: bool,
    pub removed_doc_mdp: bool,
    pub removed_usage_rights: bool,
    pub removed_lock_dicts: usize,
    pub unlocked_readonly_fields: usize,
    pub removed_field_mdp: usize,
    pub notes: Vec<String>,
}

/// Type of AcroForm field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormFieldKind {
    Text,
    Checkbox,
    Radio,
    Dropdown,
    ListBox,
    Signature,
    Button,
    Unknown(String),
}

/// Snapshot of a single AcroForm field / widget.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormFieldInfo {
    pub name: String,
    pub kind: FormFieldKind,
    pub page_index: usize,
    pub rect: PdfRect,
    pub value: Option<String>,
    pub default_value: Option<String>,
    pub options: Vec<String>,
    pub export_value: Option<String>,
    pub is_checked: bool,
    pub is_readonly: bool,
    pub is_required: bool,
    pub is_multiline: bool,
    pub is_signed: bool,
    pub flags: u32,
    pub tooltip: Option<String>,
    pub default_appearance: Option<String>,
    pub alignment: Option<i64>,
}

/// Annotation types supported for viewing and creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnnotationKind {
    Highlight,
    Underline,
    StrikeOut,
    TextNote,
    FreeText,
    Ink,
    Square,
    Circle,
    Line,
    Stamp,
    Redact,
    Link,
    Other(String),
}

/// An annotation on a PDF page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationInfo {
    pub id: String,
    pub page_index: usize,
    pub kind: AnnotationKind,
    pub rect: PdfRect,
    pub contents: Option<String>,
    pub author: Option<String>,
    pub color: [f32; 3],
    pub opacity: f32,
    pub ink_paths: Vec<Vec<(f32, f32)>>,
}

/// Options for the Nuke pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NukeOptions {
    /// Rasterization DPI for printing to clean PDF (default: 200.0).
    pub dpi: f32,
    /// JPEG quality 1..=100 for page image compression (default: 92).
    pub jpeg_quality: u8,
    /// Optional explicit output path. If None, writes `<stem>_nuked.pdf` in same directory.
    pub output_path: Option<PathBuf>,
    /// Whether to restore non-signed form fields and their values (default: true).
    pub restore_form_fields: bool,
    /// Whether to restore unsigned signature blocks (default: true).
    pub restore_unsigned_signatures: bool,
    /// Whether to preserve already-signed signature visuals in the rasterized image (default: true).
    pub preserve_signed_signatures: bool,
}

impl Default for NukeOptions {
    fn default() -> Self {
        Self {
            dpi: 200.0,
            jpeg_quality: 92,
            output_path: None,
            restore_form_fields: true,
            restore_unsigned_signatures: true,
            preserve_signed_signatures: true,
        }
    }
}

/// Report returned by the Nuke pipeline.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NukeReport {
    pub output_path: Option<PathBuf>,
    pub pages_nuked: usize,
    pub signed_signatures_preserved: usize,
    pub unsigned_signatures_restored: usize,
    pub form_fields_restored: usize,
    pub field_values_restored: usize,
    pub warnings: Vec<String>,
}

/// Diagnostics for XFA detection.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct XfaInfo {
    pub is_xfa: bool,
    pub is_dynamic_xfa: bool,
    pub packet_names: Vec<String>,
    pub field_count: usize,
}

/// Report returned after converting XFA to a standard PDF.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct XfaConvertReport {
    pub pages_generated: usize,
    pub static_elements_rendered: usize,
    pub form_fields_created: usize,
    pub data_values_bound: usize,
    pub warnings: Vec<String>,
}

/// Info about an embedded attachment / portfolio entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedFileInfo {
    pub name: String,
    pub description: Option<String>,
    pub mime_type: Option<String>,
    pub size_bytes: usize,
    pub is_pdf: bool,
}

/// Diagnostics for PDF Portfolio detection.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortfolioInfo {
    pub is_portfolio: bool,
    pub has_collection_dict: bool,
    pub embedded_files: Vec<EmbeddedFileInfo>,
}

/// Options for flattening a PDF portfolio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioFlattenOptions {
    /// Skip the generic Adobe portfolio cover sheet page if detected (default: true).
    pub skip_cover_sheet: bool,
    /// Recursively flatten nested PDF portfolios (default: true).
    pub recursive: bool,
    /// Convert any embedded XFA PDFs to standard PDFs (default: true).
    pub convert_embedded_xfa: bool,
    /// Add top-level bookmarks for each embedded file (default: true).
    pub add_bookmarks: bool,
}

impl Default for PortfolioFlattenOptions {
    fn default() -> Self {
        Self {
            skip_cover_sheet: true,
            recursive: true,
            convert_embedded_xfa: true,
            add_bookmarks: true,
        }
    }
}

/// Report returned after flattening a PDF portfolio.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortfolioFlattenReport {
    pub files_flattened: usize,
    pub total_pages: usize,
    pub skipped_files: Vec<String>,
    pub bookmarks_created: usize,
    pub warnings: Vec<String>,
}

/// Watermark configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatermarkOptions {
    pub text: String,
    pub font_size: f32,
    pub opacity: f32,
    pub rotation_deg: f32,
    pub color: [f32; 3],
}

impl Default for WatermarkOptions {
    fn default() -> Self {
        Self {
            text: "CONFIDENTIAL".to_string(),
            font_size: 48.0,
            opacity: 0.25,
            rotation_deg: 45.0,
            color: [0.5, 0.5, 0.5],
        }
    }
}

/// Bates numbering configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatesOptions {
    pub prefix: String,
    pub suffix: String,
    pub start_number: u64,
    pub digits: usize,
    pub font_size: f32,
    /// Position: bottom-right, bottom-left, bottom-center, top-right, top-left, top-center.
    pub position: String,
}

impl Default for BatesOptions {
    fn default() -> Self {
        Self {
            prefix: "DOC-".to_string(),
            suffix: String::new(),
            start_number: 1,
            digits: 6,
            font_size: 10.0,
            position: "bottom-right".to_string(),
        }
    }
}

#[cfg(test)]
mod page_geometry_tests {
    use super::*;

    fn info(rotation: i32) -> PageInfo {
        PageInfo { index: 0, width_pt: 200.0, height_pt: 100.0, rotation, origin_x: 10.0, origin_y: 20.0 }
    }

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn unrotated_flips_y_and_honours_crop_origin() {
        let p = info(0);
        // Crop-box bottom-left is the display bottom-left.
        assert!(close(p.pdf_to_display(10.0, 20.0), (0.0, 100.0)));
        assert!(close(p.pdf_to_display(210.0, 120.0), (200.0, 0.0)));
    }

    #[test]
    fn rotation_corners() {
        // 90 clockwise: displayed 100 x 200; PDF bottom-left goes to top-left.
        let p = info(90);
        assert_eq!(p.display_size(), (100.0, 200.0));
        assert!(close(p.pdf_to_display(10.0, 20.0), (0.0, 0.0)));
        assert!(close(p.pdf_to_display(210.0, 120.0), (100.0, 200.0)));
        // 180: bottom-left -> top-right.
        let p = info(180);
        assert!(close(p.pdf_to_display(10.0, 20.0), (200.0, 0.0)));
        // 270: bottom-left -> bottom-right.
        let p = info(270);
        assert_eq!(p.display_size(), (100.0, 200.0));
        assert!(close(p.pdf_to_display(10.0, 20.0), (100.0, 200.0)));
    }

    #[test]
    fn roundtrip_all_rotations() {
        for rot in [0, 90, 180, 270] {
            let p = info(rot);
            for &(x, y) in &[(10.0, 20.0), (55.5, 77.0), (210.0, 120.0)] {
                let (dx, dy) = p.pdf_to_display(x, y);
                let (rx, ry) = p.display_to_pdf(dx, dy);
                assert!(close((rx, ry), (x, y)), "rot {rot}: {x},{y} -> {rx},{ry}");
                let (dw, dh) = p.display_size();
                assert!(dx >= -1e-3 && dx <= dw + 1e-3 && dy >= -1e-3 && dy <= dh + 1e-3);
            }
        }
    }

    #[test]
    fn rect_roundtrip_rotated() {
        let p = info(90);
        let r = PdfRect::new(30.0, 40.0, 80.0, 60.0);
        let (l, t, w, h) = p.pdf_rect_to_display(r);
        assert!((w - 20.0).abs() < 1e-3 && (h - 50.0).abs() < 1e-3);
        let back = p.display_rect_to_pdf(l, t, w, h);
        assert!((back.x1 - r.x1).abs() < 1e-3 && (back.y2 - r.y2).abs() < 1e-3);
        assert!((back.x2 - r.x2).abs() < 1e-3 && (back.y1 - r.y1).abs() < 1e-3);
    }
}
