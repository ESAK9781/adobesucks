use crate::theme::Theme;
use gpui::{App, RenderImage, Window};
use pdf_engine::{
    AnnotationInfo, DocumentMetadata, FormFieldInfo, NukeOptions, OutlineItem, PageInfo,
    PdfDocument, PdfRect, PortfolioInfo, SearchMatch, SecurityReport, XfaInfo,
};
use pdf_sign::{CertificateInfo, SignatureInspection};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Shared callback for dispatching `UiAction`s from any UI component back to the root app.
pub type ActionDispatcher = Arc<dyn Fn(UiAction, &mut Window, &mut App)>;

/// Active editing / interaction tool (single-key Acrobat-inspired shortcuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    Select,      // V
    Hand,        // P
    Highlight,   // H
    Underline,   // U
    StrikeOut,   // K
    TextBox,     // T
    StickyNote,  // N
    Ink,         // I
    Rectangle,   // B
    Redact,      // R
    SignPlace,   // S
    FormEdit,    // F
}

impl ToolMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Hand => "Hand",
            Self::Highlight => "Highlight",
            Self::Underline => "Underline",
            Self::StrikeOut => "Strikeout",
            Self::TextBox => "Text",
            Self::StickyNote => "Note",
            Self::Ink => "Draw",
            Self::Rectangle => "Box",
            Self::Redact => "Redact",
            Self::SignPlace => "Sign",
            Self::FormEdit => "Forms",
        }
    }

    pub fn shortcut(&self) -> &'static str {
        match self {
            Self::Select => "V",
            Self::Hand => "P",
            Self::Highlight => "H",
            Self::Underline => "U",
            Self::StrikeOut => "K",
            Self::TextBox => "T",
            Self::StickyNote => "N",
            Self::Ink => "I",
            Self::Rectangle => "B",
            Self::Redact => "R",
            Self::SignPlace => "S",
            Self::FormEdit => "F",
        }
    }
}

/// Page layout mode in the main canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Continuous,
    SinglePage,
    FacingTwoUp,
}

/// Page visual reading filter mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingMode {
    Normal,
    Sepia,
    NightInvert,
}

/// Left sidebar active tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Thumbnails,
    Outline,
    Attachments,
    SecurityAndSignatures,
}

/// Right inspector active tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Properties,
    FormFields,
    Metadata,
}

/// Toast notification severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Transient toast notification.
#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub title: String,
    pub detail: Option<String>,
}

/// Active modal dialog.
#[derive(Debug, Clone, PartialEq)]
pub enum ModalKind {
    None,
    CommandPalette,
    ShortcutsHelp,
    NukeConfirm,
    MergeQueue,
    SplitPages,
    SignDocument {
        target_field: Option<String>,
        target_page: usize,
        target_rect: PdfRect,
    },
    Watermark,
    BatesNumbering,
    ExportImages,
}

/// Undo/redo snapshot (stores serialized PDF bytes + description).
#[derive(Debug, Clone)]
pub struct UndoEntry {
    pub label: String,
    pub pdf_bytes: Arc<Vec<u8>>,
}

/// State of a single open PDF document tab.
pub struct DocumentTab {
    pub id: String,
    pub title: String,
    pub path: Option<PathBuf>,
    pub doc: PdfDocument,
    pub page_infos: Vec<PageInfo>,
    pub metadata: DocumentMetadata,
    pub security: SecurityReport,
    pub xfa: XfaInfo,
    pub portfolio: PortfolioInfo,
    pub outline: Vec<OutlineItem>,
    pub form_fields: Vec<FormFieldInfo>,
    pub annotations: Vec<AnnotationInfo>,
    pub signatures: Vec<SignatureInspection>,

    pub current_page: usize,
    pub zoom: f32,
    pub view_mode: ViewMode,
    pub scroll_y: f32,

    /// Cached rendered full pages keyed by (page_index, zoom_bucket_percent).
    pub page_cache: HashMap<(usize, u32), Arc<RenderImage>>,
    /// Cached page thumbnails keyed by page_index.
    pub thumb_cache: HashMap<usize, Arc<RenderImage>>,

    /// Search state for this tab.
    pub search_query: String,
    pub search_matches: Vec<SearchMatch>,
    pub active_match_index: usize,

    /// Active selection state.
    pub selected_annotation_id: Option<String>,
    pub selected_field_name: Option<String>,
    pub editing_field_name: Option<String>,
    pub editing_field_buffer: String,

    /// Dismissed contextual smart banners.
    pub dismissed_lock_banner: bool,
    pub dismissed_xfa_banner: bool,
    pub dismissed_portfolio_banner: bool,

    /// Undo / Redo stacks.
    pub undo_stack: Vec<UndoEntry>,
    pub redo_stack: Vec<UndoEntry>,
}

impl DocumentTab {
    pub fn from_document(doc: PdfDocument) -> Self {
        let title = doc
            .source_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled.pdf")
            .to_string();
        let path = doc.source_path.clone();
        let mut tab = Self {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            path,
            doc,
            page_infos: Vec::new(),
            metadata: DocumentMetadata::default(),
            security: SecurityReport::default(),
            xfa: XfaInfo::default(),
            portfolio: PortfolioInfo::default(),
            outline: Vec::new(),
            form_fields: Vec::new(),
            annotations: Vec::new(),
            signatures: Vec::new(),
            current_page: 0,
            zoom: 1.0,
            view_mode: ViewMode::Continuous,
            scroll_y: 0.0,
            page_cache: HashMap::new(),
            thumb_cache: HashMap::new(),
            search_query: String::new(),
            search_matches: Vec::new(),
            active_match_index: 0,
            selected_annotation_id: None,
            selected_field_name: None,
            editing_field_name: None,
            editing_field_buffer: String::new(),
            dismissed_lock_banner: false,
            dismissed_xfa_banner: false,
            dismissed_portfolio_banner: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        };
        tab.refresh_derived();
        tab
    }

    /// Re-extract all structural diagnostics, form fields, annotations, and signatures after an edit.
    pub fn refresh_derived(&mut self) {
        self.page_infos = self.doc.page_infos();
        self.metadata = self.doc.metadata();
        self.security = self.doc.inspect_security();
        self.xfa = self.doc.inspect_xfa();
        self.portfolio = self.doc.inspect_portfolio();
        self.outline = self.doc.outline();
        self.form_fields = self.doc.form_fields();
        self.annotations = self.doc.annotations(None);
        self.signatures = pdf_sign::inspect_signatures(&self.doc.raw_bytes).unwrap_or_default();
        if !self.page_infos.is_empty() && self.current_page >= self.page_infos.len() {
            self.current_page = self.page_infos.len() - 1;
        }
        self.page_cache.clear();
        self.thumb_cache.clear();
    }

    /// Push the current document bytes onto the undo stack before mutating.
    pub fn push_undo(&mut self, label: impl Into<String>) {
        self.undo_stack.push(UndoEntry {
            label: label.into(),
            pdf_bytes: self.doc.raw_bytes.clone(),
        });
        if self.undo_stack.len() > 30 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }
}

/// Modal form inputs kept in workspace state so UI controls remain stateless and clean.
#[derive(Debug, Clone)]
pub struct ModalFormState {
    pub palette_query: String,
    pub palette_selected: usize,
    pub nuke_opts: NukeOptions,
    pub merge_entries: Vec<MergeEntry>,
    pub split_ranges: String,
    pub watermark_text: String,
    pub watermark_opacity: f32,
    pub watermark_font_size: f32,
    pub bates_prefix: String,
    pub sign_p12_path: String,
    pub sign_password: String,
    pub sign_reason: String,
    pub sign_location: String,
    pub sign_visible: bool,
    pub discovered_certs: Vec<CertificateInfo>,
    pub selected_cert_index: Option<usize>,
    pub search_bar_open: bool,
    pub search_input: String,
    // ---- modals area ----
    pub modal_busy: bool,
    pub split_dir: Option<PathBuf>,
    pub export_dpi: f32,
    pub export_jpeg: bool,
    pub export_pages: String,
    pub export_dir: Option<PathBuf>,
    pub watermark_rotation: f32,
    pub bates_start_text: String,
    pub bates_digits: usize,
    pub bates_position: &'static str,
}

/// One row of the merge queue: an open tab's in-memory bytes and/or a file on disk.
#[derive(Debug, Clone)]
pub struct MergeEntry {
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: Option<Arc<Vec<u8>>>,
}

/// Segmented-control choices in modals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModalSetting {
    NukeDpi(f32),
    ExportDpi(f32),
    ExportJpeg(bool),
    WatermarkOpacity(f32),
    WatermarkSize(f32),
    WatermarkRotation(f32),
    BatesDigits(usize),
    BatesPosition(&'static str),
}

/// Checkbox toggles in modals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalFlag {
    NukeRestoreFields,
    NukeRestoreUnsigned,
    NukePreserveSigned,
    SignVisible,
}

impl Default for ModalFormState {
    fn default() -> Self {
        Self {
            palette_query: String::new(),
            palette_selected: 0,
            nuke_opts: NukeOptions::default(),
            merge_entries: Vec::new(),
            split_ranges: String::new(),
            watermark_text: "CONFIDENTIAL".to_string(),
            watermark_opacity: 0.25,
            watermark_font_size: 48.0,
            bates_prefix: "DOC-".to_string(),
            sign_p12_path: String::new(),
            sign_password: String::new(),
            sign_reason: "Approved".to_string(),
            sign_location: String::new(),
            sign_visible: true,
            discovered_certs: Vec::new(),
            selected_cert_index: None,
            search_bar_open: false,
            search_input: String::new(),
            modal_busy: false,
            split_dir: None,
            export_dpi: 150.0,
            export_jpeg: false,
            export_pages: String::new(),
            export_dir: None,
            watermark_rotation: 45.0,
            bates_start_text: "1".to_string(),
            bates_digits: 6,
            bates_position: "bottom-right",
        }
    }
}

/// Unified UI action enum dispatched from toolbar, sidebar, inspector, palette, modals, and overlays.
#[derive(Debug, Clone)]
pub enum UiAction {
    OpenFileDialog,
    OpenPath(PathBuf),
    SaveDocument,
    SaveDocumentAs,
    CloseTab(usize),
    SelectTab(usize),
    NewSampleDocument(String),

    SetTool(ToolMode),
    SetViewMode(ViewMode),
    SetReadingMode(ReadingMode),
    ToggleTheme,
    ToggleLeftSidebar,
    ToggleRightInspector,
    SetSidebarTab(SidebarTab),
    SetInspectorTab(InspectorTab),

    GoToPage(usize),
    NextPage,
    PrevPage,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ZoomFitWidth,
    ZoomFitPage,

    RotateCurrentPage(i32),
    RotatePage(usize, i32),
    DeletePage(usize),
    MovePage { from: usize, to: usize },
    InsertBlankPage(usize),

    StripAllLocks,
    OpenModal(ModalKind),
    CloseModal,
    ExecuteNuke,
    ExecuteXfaConvert,
    ExecuteFlattenPortfolio,
    ExecuteMerge,
    ExecuteSplit,
    ExecuteWatermark,
    ExecuteBates,
    ExecuteApplyRedactions,
    ExecuteSign,
    RefreshCertificates,

    UpdateFormField { name: String, value: String },
    ToggleCheckbox { name: String, checked: bool },
    AddAnnotation(AnnotationInfo),
    RemoveAnnotation { page_index: usize, id: String },
    SelectAnnotation(Option<String>),
    SelectField(Option<String>),
    UpdateMetadata(DocumentMetadata),

    ToggleSearchBar,
    RunSearch(String),
    NextSearchMatch,
    PrevSearchMatch,

    Undo,
    Redo,
    DismissBanner(String),
    DismissToast(u64),
    ShowToast(ToastKind, String, Option<String>),

    /// Give keyboard focus to a text input (or clear focus with `None`).
    FocusText(Option<TextTarget>),
    /// Enter pressed inside the focused text input.
    SubmitText(TextTarget),

    // ---- modals area ----
    SetModalSetting(ModalSetting),
    ToggleModalFlag(ModalFlag),
    SelectCertificate(usize),
    ChooseP12,
    ChooseNukeOutput,
    ChooseSplitDir,
    ChooseExportDir,
    MergeAddFiles,
    MergeMove(usize, i32),
    MergeRemove(usize),
    ExecuteExportImages,
}

/// Every editable single-line text input in the app. Keystrokes are routed to
/// `WorkspaceState::text_buffer_mut(target)` while `WorkspaceState::text_focus` is set.
/// Add a variant + a `text_buffer_mut` arm for each new input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextTarget {
    SplitRanges,
    WatermarkText,
    BatesPrefix,
    // ---- modals area ----
    BatesStart,
    SignPassword,
    SignReason,
    SignLocation,
    ExportPages,
}

impl TextTarget {
    /// Password-style inputs render masked.
    pub fn is_secret(self) -> bool {
        self == TextTarget::SignPassword
    }
}

/// Root shared state of the UnbindPDF desktop application.
pub struct WorkspaceState {
    pub theme: Theme,
    pub tabs: Vec<DocumentTab>,
    pub active_tab: usize,
    pub tool: ToolMode,
    pub reading_mode: ReadingMode,
    pub left_sidebar_open: bool,
    pub right_inspector_open: bool,
    pub sidebar_tab: SidebarTab,
    pub inspector_tab: InspectorTab,
    pub active_modal: ModalKind,
    pub modal_form: ModalFormState,
    pub toasts: Vec<Toast>,
    pub next_toast_id: u64,
    pub recent_files: Vec<PathBuf>,
    pub active_color: [f32; 3],
    /// Text input that currently receives typed characters.
    pub text_focus: Option<TextTarget>,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self {
            theme: Theme::dark(),
            tabs: Vec::new(),
            active_tab: 0,
            tool: ToolMode::Select,
            reading_mode: ReadingMode::Normal,
            left_sidebar_open: true,
            right_inspector_open: true,
            sidebar_tab: SidebarTab::Thumbnails,
            inspector_tab: InspectorTab::Properties,
            active_modal: ModalKind::None,
            modal_form: ModalFormState::default(),
            toasts: Vec::new(),
            next_toast_id: 1,
            recent_files: Vec::new(),
            active_color: [1.0, 0.88, 0.25], // warm highlight yellow
            text_focus: None,
        }
    }
}

impl WorkspaceState {
    pub fn current_tab(&self) -> Option<&DocumentTab> {
        self.tabs.get(self.active_tab)
    }

    pub fn current_tab_mut(&mut self) -> Option<&mut DocumentTab> {
        self.tabs.get_mut(self.active_tab)
    }

    /// Backing string for a text input.
    pub fn text_buffer_mut(&mut self, target: TextTarget) -> Option<&mut String> {
        let f = &mut self.modal_form;
        Some(match target {
            TextTarget::SplitRanges => &mut f.split_ranges,
            TextTarget::WatermarkText => &mut f.watermark_text,
            TextTarget::BatesPrefix => &mut f.bates_prefix,
            TextTarget::BatesStart => &mut f.bates_start_text,
            TextTarget::SignPassword => &mut f.sign_password,
            TextTarget::SignReason => &mut f.sign_reason,
            TextTarget::SignLocation => &mut f.sign_location,
            TextTarget::ExportPages => &mut f.export_pages,
        })
    }

    pub fn text_value(&mut self, target: TextTarget) -> String {
        self.text_buffer_mut(target).map(|s| s.clone()).unwrap_or_default()
    }

    pub fn push_toast(&mut self, kind: ToastKind, title: impl Into<String>, detail: Option<String>) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            title: title.into(),
            detail,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }
}
