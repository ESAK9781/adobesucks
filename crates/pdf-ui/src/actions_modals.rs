//! Handlers for modal dialogs: merge, nuke, split, sign, watermark, Bates, export images.

use crate::dialogs::DialogExt;
use crate::state::{
    MergeEntry, ModalFlag, ModalKind, ModalSetting, TextTarget, ToastKind, UiAction,
};
use crate::{AdobeSucksApp, file_name, parse_page_ranges, tab_stem};
use gpui::Context;
use pdf_engine::{PdfDocument, PdfRect};
use std::path::{Path, PathBuf};

/// `dir/stem.ext`, or `dir/stem (2).ext`, `(3)`… if the file already exists.
pub(crate) fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..10_000)
        .map(|n| dir.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Default nuke output: `<stem>_nuked.pdf` beside the source file (None for untitled tabs).
pub(crate) fn nuke_default_output(tab: &crate::state::DocumentTab) -> Option<PathBuf> {
    let dir = tab.path.as_deref()?.parent()?;
    Some(unique_path(dir, &format!("{}_nuked", tab_stem(tab)), "pdf"))
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

impl AdobeSucksApp {
    pub(crate) fn open_modal(&mut self, kind: ModalKind, cx: &mut Context<Self>) {
        if kind == ModalKind::CommandPalette {
            self.state.modal_form.palette_query.clear();
            self.state.modal_form.palette_selected = 0;
        }
        let needs_doc = matches!(
            kind,
            ModalKind::NukeConfirm
                | ModalKind::SplitPages
                | ModalKind::SignDocument { .. }
                | ModalKind::Watermark
                | ModalKind::BatesNumbering
                | ModalKind::ExportImages
        );
        if needs_doc && self.state.tabs.is_empty() {
            self.toast(ToastKind::Info, "Open a PDF first", None, cx);
            return;
        }
        self.state.modal_form.modal_busy = false;
        let focus = match &kind {
            ModalKind::MergeQueue => {
                self.seed_merge_queue();
                None
            }
            ModalKind::NukeConfirm => {
                self.state.modal_form.nuke_opts.output_path = None;
                None
            }
            ModalKind::SplitPages => {
                self.state.modal_form.split_dir = None;
                Some(TextTarget::SplitRanges)
            }
            ModalKind::SignDocument { .. } => {
                self.state.modal_form.sign_password.clear();
                self.state.modal_form.sign_p12_path.clear();
                self.refresh_certificates(cx, true);
                Some(TextTarget::SignPassword)
            }
            ModalKind::Watermark => Some(TextTarget::WatermarkText),
            ModalKind::BatesNumbering => Some(TextTarget::BatesPrefix),
            ModalKind::ExportImages => {
                self.state.modal_form.export_dir = None;
                Some(TextTarget::ExportPages)
            }
            _ => None,
        };
        self.state.active_modal = kind;
        self.state.text_focus = focus;
    }

    /// Debug aid: `ADOBESUCKS_DEBUG_MODAL=merge|nuke|split|sign|watermark|bates|export` opens a modal at launch.
    pub(crate) fn debug_modal_from_env(&mut self, cx: &mut Context<Self>) {
        let Ok(name) = std::env::var("ADOBESUCKS_DEBUG_MODAL") else { return };
        let kind = match name.as_str() {
            "merge" => ModalKind::MergeQueue,
            "nuke" => ModalKind::NukeConfirm,
            "split" => ModalKind::SplitPages,
            "sign" => ModalKind::SignDocument {
                target_field: None,
                target_page: 0,
                target_rect: PdfRect::new(360.0, 60.0, 560.0, 120.0),
            },
            "watermark" => ModalKind::Watermark,
            "bates" => ModalKind::BatesNumbering,
            "export" => ModalKind::ExportImages,
            "setup" => ModalKind::FirstRunSetup,
            _ => return,
        };
        self.open_modal(kind, cx);
    }

    pub(crate) fn handle_modal_action(&mut self, action: UiAction, cx: &mut Context<Self>) {
        let f = &mut self.state.modal_form;
        match action {
            UiAction::SetModalSetting(s) => match s {
                ModalSetting::NukeDpi(v) => f.nuke_opts.dpi = v,
                ModalSetting::ExportDpi(v) => f.export_dpi = v,
                ModalSetting::ExportJpeg(v) => f.export_jpeg = v,
                ModalSetting::WatermarkOpacity(v) => f.watermark_opacity = v,
                ModalSetting::WatermarkSize(v) => f.watermark_font_size = v,
                ModalSetting::WatermarkRotation(v) => f.watermark_rotation = v,
                ModalSetting::BatesDigits(v) => f.bates_digits = v,
                ModalSetting::BatesPosition(v) => f.bates_position = v,
            },
            UiAction::ToggleModalFlag(flag) => match flag {
                ModalFlag::NukeRestoreFields => f.nuke_opts.restore_form_fields ^= true,
                ModalFlag::NukeRestoreUnsigned => f.nuke_opts.restore_unsigned_signatures ^= true,
                ModalFlag::NukePreserveSigned => f.nuke_opts.preserve_signed_signatures ^= true,
                ModalFlag::SignVisible => f.sign_visible ^= true,
                ModalFlag::SetupInstallCli => f.setup_install_cli ^= true,
                ModalFlag::SetupInstallExplorer => f.setup_install_explorer ^= true,
            },
            UiAction::SelectCertificate(i) => {
                if i < f.discovered_certs.len() {
                    f.selected_cert_index = Some(i);
                    f.sign_p12_path.clear();
                }
            }
            UiAction::ChooseP12 => {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Choose Certificate")
                    .add_filter("PKCS#12", &["p12", "pfx"])
                    .pick_file_h()
                {
                    f.sign_p12_path = p.display().to_string();
                    f.selected_cert_index = None;
                }
            }
            UiAction::ChooseNukeOutput => {
                let Some(tab) = self.state.current_tab() else { return };
                let mut d = rfd::FileDialog::new()
                    .set_title("Save Nuked PDF As")
                    .add_filter("PDF", &["pdf"])
                    .set_file_name(format!("{}_nuked.pdf", tab_stem(tab)));
                if let Some(dir) = tab.path.as_deref().and_then(Path::parent) {
                    d = d.set_directory(dir);
                }
                if let Some(p) = d.save_file_h() {
                    self.state.modal_form.nuke_opts.output_path = Some(p);
                }
            }
            UiAction::ChooseSplitDir => {
                if let Some(d) = rfd::FileDialog::new().set_title("Output Folder").pick_folder_h() {
                    f.split_dir = Some(d);
                }
            }
            UiAction::ChooseExportDir => {
                if let Some(d) = rfd::FileDialog::new().set_title("Output Folder").pick_folder_h() {
                    f.export_dir = Some(d);
                }
            }
            UiAction::MergeAddFiles => {
                if let Some(paths) = rfd::FileDialog::new()
                    .set_title("Add PDFs")
                    .add_filter("PDF", &["pdf"])
                    .pick_files_h()
                {
                    self.add_merge_paths(paths);
                }
            }
            UiAction::MergeMove(i, delta) => {
                let n = f.merge_entries.len() as i64;
                let j = i as i64 + delta as i64;
                if (i as i64) < n && (0..n).contains(&j) {
                    f.merge_entries.swap(i, j as usize);
                }
            }
            UiAction::MergeRemove(i) => {
                if i < f.merge_entries.len() {
                    f.merge_entries.remove(i);
                }
            }
            UiAction::ExecuteExportImages => self.execute_export_images(cx),
            _ => {}
        }
    }

    // ---------------------------------------------------------------- merge

    fn seed_merge_queue(&mut self) {
        let entries = self
            .state
            .tabs
            .iter()
            .map(|t| MergeEntry {
                name: t.title.clone(),
                path: t.path.clone(),
                bytes: Some(t.doc.raw_bytes.clone()),
            })
            .collect();
        self.state.modal_form.merge_entries = entries;
    }

    /// Append PDFs on disk to the merge queue (used by the file picker and drag-and-drop).
    pub(crate) fn add_merge_paths(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                self.state.modal_form.merge_entries.push(MergeEntry {
                    name: file_name(&p),
                    path: Some(p),
                    bytes: None,
                });
            }
        }
    }

    pub(crate) fn execute_merge(&mut self, cx: &mut Context<Self>) {
        if self.state.modal_form.modal_busy {
            return;
        }
        let entries = self.state.modal_form.merge_entries.clone();
        if entries.len() < 2 {
            self.toast(ToastKind::Warning, "Add at least two PDFs to merge", None, cx);
            return;
        }
        let first_path = entries.iter().find_map(|e| e.path.clone());
        let dir = first_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(home_dir);
        let stem = first_path
            .as_deref()
            .and_then(Path::file_stem)
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| entries[0].name.trim_end_matches(".pdf").to_string());
        let Some(out) = rfd::FileDialog::new()
            .set_title("Save Merged PDF")
            .add_filter("PDF", &["pdf"])
            .set_directory(&dir)
            .set_file_name(format!("{stem}_merged.pdf"))
            .save_file_h()
        else {
            return;
        };

        self.state.modal_form.modal_busy = true;
        let count = entries.len();
        let out_bg = out.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut docs = Vec::new();
                    for e in &entries {
                        let bytes = match (&e.bytes, &e.path) {
                            (Some(b), _) => b.as_ref().clone(),
                            (None, Some(p)) => std::fs::read(p)
                                .map_err(|err| format!("Couldn't read {}: {err}", e.name))?,
                            (None, None) => return Err(format!("{} has no data", e.name)),
                        };
                        let d = PdfDocument::from_bytes(bytes)
                            .map_err(|err| format!("Couldn't open {}: {err}", e.name))?;
                        docs.push(d.doc);
                    }
                    let mut merged = pdf_engine::pages::merge_documents(&docs).map_err(|e| e.to_string())?;
                    let mut buf = Vec::new();
                    merged.save_to(&mut buf).map_err(|e| e.to_string())?;
                    std::fs::write(&out_bg, &buf)
                        .map_err(|e| format!("Couldn't write {}: {e}", out_bg.display()))?;
                    Ok(buf)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.modal_form.modal_busy = false;
                match result {
                    Ok(bytes) => {
                        this.state.modal_form.merge_entries.clear();
                        match this.open_bytes_as_tab(bytes, file_name(&out), Some(out.clone())) {
                            Ok(()) => {
                                this.state.active_modal = ModalKind::None;
                                this.state.text_focus = None;
                                this.toast(
                                    ToastKind::Success,
                                    format!("Merged {count} PDFs"),
                                    Some(out.display().to_string()),
                                    cx,
                                );
                            }
                            Err(e) => this.error("Merged PDF is unreadable", e, cx),
                        }
                    }
                    Err(e) => this.error("Merge failed", e, cx),
                }
                this.prerender_active(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ----------------------------------------------------------------- nuke

    pub(crate) fn execute_nuke(&mut self, cx: &mut Context<Self>) {
        if self.state.modal_form.modal_busy {
            return;
        }
        let Some(tab) = self.state.current_tab() else { return };
        let opts = self.state.modal_form.nuke_opts.clone();
        let out = match opts.output_path.clone().or_else(|| nuke_default_output(tab)) {
            Some(p) => p,
            None => {
                // Untitled document: the user must say where to save.
                let Some(p) = rfd::FileDialog::new()
                    .set_title("Save Nuked PDF As")
                    .add_filter("PDF", &["pdf"])
                    .set_file_name(format!("{}_nuked.pdf", tab_stem(tab)))
                    .save_file_h()
                else {
                    return;
                };
                p
            }
        };
        let bytes = tab.doc.raw_bytes.clone();
        let source = tab.path.clone();
        self.state.modal_form.modal_busy = true;
        cx.spawn(async move |this, cx| {
            let out_bg = out.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (nuked, report) =
                        pdf_engine::nuke::nuke_pdf_bytes(&bytes, source.as_deref(), &opts)
                            .map_err(|e| e.to_string())?;
                    std::fs::write(&out_bg, &nuked)
                        .map_err(|e| format!("Couldn't write {}: {e}", out_bg.display()))?;
                    Ok::<_, String>((nuked, report))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.modal_form.modal_busy = false;
                match result {
                    Ok((bytes, report)) => {
                        match this.open_bytes_as_tab(bytes, file_name(&out), Some(out.clone())) {
                            Ok(()) => {
                                this.state.active_modal = ModalKind::None;
                                let mut detail = format!(
                                    "{} pages rebuilt, {} fields restored\n{}",
                                    report.pages_nuked,
                                    report.form_fields_restored,
                                    out.display()
                                );
                                if !report.warnings.is_empty() {
                                    detail.push_str(&format!("\n{} warning(s)", report.warnings.len()));
                                }
                                this.toast(ToastKind::Success, "Nuked: clean, unrestricted PDF", Some(detail), cx);
                            }
                            Err(e) => this.error("Nuked PDF is unreadable", e, cx),
                        }
                    }
                    Err(e) => this.error("Nuke failed", e, cx),
                }
                this.prerender_active(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ---------------------------------------------------------------- split

    pub(crate) fn execute_split(&mut self, cx: &mut Context<Self>) {
        if self.state.modal_form.modal_busy {
            return;
        }
        let Some(tab) = self.state.current_tab() else { return };
        let count = tab.page_infos.len();
        let ranges = match parse_page_ranges(&self.state.modal_form.split_ranges, count) {
            Ok(r) => r,
            Err(e) => return self.error("Invalid page ranges", e, cx),
        };
        let stem = tab_stem(tab);
        let dir = match self
            .state
            .modal_form
            .split_dir
            .clone()
            .or_else(|| tab.path.as_deref().and_then(Path::parent).map(Path::to_path_buf))
        {
            Some(d) => d,
            None => match rfd::FileDialog::new().set_title("Output Folder").pick_folder_h() {
                Some(d) => d,
                None => return,
            },
        };
        let doc = tab.doc.doc.clone();
        self.state.modal_form.modal_busy = true;
        cx.spawn(async move |this, cx| {
            let dir_bg = dir.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let parts = pdf_engine::pages::split_document(&doc, &ranges)
                        .map_err(|e| format!("Split failed: {e}"))?;
                    let mut written = Vec::new();
                    for (i, mut part) in parts.into_iter().enumerate() {
                        let (a, b) = ranges[i];
                        let path = unique_path(&dir_bg, &format!("{stem}_p{}-{}", a + 1, b + 1), "pdf");
                        part.save(&path)
                            .map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
                        written.push(path);
                    }
                    Ok::<_, String>(written)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.modal_form.modal_busy = false;
                match result {
                    Ok(written) => {
                        this.state.active_modal = ModalKind::None;
                        this.state.text_focus = None;
                        for p in written.iter().take(4) {
                            this.open_path(p, cx);
                        }
                        this.toast(
                            ToastKind::Success,
                            format!("Split into {} file(s)", written.len()),
                            Some(dir.display().to_string()),
                            cx,
                        );
                    }
                    Err(e) => this.error("Split failed", e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----------------------------------------------------------------- sign

    pub(crate) fn execute_sign(&mut self, cx: &mut Context<Self>) {
        if self.state.modal_form.modal_busy {
            return;
        }
        let form = self.state.modal_form.clone();
        let modal = self.state.active_modal.clone();
        let Some(tab) = self.state.current_tab_mut() else { return };
        let (field_name, page_index, rect) = match modal {
            ModalKind::SignDocument { target_field, target_page, target_rect } => {
                (target_field, target_page, target_rect)
            }
            _ => (None, tab.current_page, PdfRect::new(360.0, 60.0, 560.0, 120.0)),
        };

        let source = if !form.sign_p12_path.trim().is_empty() {
            Ok(pdf_sign::CertificateSource::Pkcs12 { path: form.sign_p12_path.trim().to_string() })
        } else if let Some(cert) = form.selected_cert_index.and_then(|i| form.discovered_certs.get(i)) {
            Ok(cert.source.clone())
        } else {
            Err("Choose a certificate or a .p12 file first".to_string())
        };
        let source = match source {
            Ok(s) => s,
            Err(e) => return self.error("Can't sign", e, cx),
        };

        let appearance = pdf_sign::SignatureAppearance {
            page_index,
            rect: rect.to_array(),
            visible: form.sign_visible,
            reason: Some(form.sign_reason.clone()).filter(|s| !s.trim().is_empty()),
            location: Some(form.sign_location.clone()).filter(|s| !s.trim().is_empty()),
            contact_info: None,
            field_name,
        };
        if let Err(e) = tab.doc.sync_bytes() {
            return self.error("Can't sign", e, cx);
        }
        let bytes = tab.doc.raw_bytes.clone();

        // Ask where to save before touching the token, so a cancel never costs a PIN prompt.
        // Signed bytes must be written verbatim: re-serializing would break the ByteRange.
        let stem = tab_stem(tab);
        let mut dialog = rfd::FileDialog::new()
            .set_title("Save Signed PDF")
            .add_filter("PDF", &["pdf"])
            .set_file_name(format!("{stem}_signed.pdf"));
        if let Some(dir) = tab.path.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(dir);
        }
        let Some(target) = dialog.save_file_h() else {
            self.toast(ToastKind::Info, "Signing cancelled", None, cx);
            return;
        };

        let password = form.sign_password.clone();
        self.state.modal_form.modal_busy = true;
        cx.spawn(async move |this, cx| {
            let target_bg = target.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    // Token login / Keychain prompts happen here, off the UI thread.
                    let signer = build_signer(&source, &password)?;
                    let signed = pdf_sign::sign_pdf_bytes(&bytes, signer.as_ref(), &appearance)
                        .map_err(|e| format!("Signing failed: {e}"))?;
                    std::fs::write(&target_bg, &signed)
                        .map_err(|e| format!("Couldn't write {}: {e}", target_bg.display()))?;
                    Ok::<_, String>(signer.subject_cn())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.modal_form.modal_busy = false;
                match result {
                    Ok(name) => {
                        this.state.active_modal = ModalKind::None;
                        this.state.text_focus = None;
                        this.state.modal_form.sign_password.clear();
                        this.open_path(&target, cx);
                        this.toast(
                            ToastKind::Success,
                            format!("Signed by {name}"),
                            Some(target.display().to_string()),
                            cx,
                        );
                    }
                    Err(e) => this.error("Can't sign", e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_certificates(&mut self, cx: &mut Context<Self>, quiet: bool) {
        let mut certs = Vec::new();
        let mut errors = Vec::new();
        for module in pdf_sign::pkcs11::discover_pkcs11_modules() {
            match pdf_sign::pkcs11::list_pkcs11_certificates(&module) {
                Ok(c) => certs.extend(c),
                Err(e) => errors.push(format!("{module}: {e}")),
            }
        }
        match pdf_sign::keychain::list_keychain_identities() {
            Ok(c) => certs.extend(c),
            Err(e) => errors.push(format!("Keychain: {e}")),
        }
        let n = certs.len();
        let selected = if certs.is_empty() { None } else { Some(0) };
        self.state.modal_form.discovered_certs = certs;
        if self.state.modal_form.sign_p12_path.is_empty() {
            self.state.modal_form.selected_cert_index = selected;
        }
        if quiet {
            return;
        }
        let detail = if errors.is_empty() { None } else { Some(errors.join("\n")) };
        if n == 0 {
            self.toast(ToastKind::Warning, "No signing certificates found", detail, cx);
        } else {
            self.toast(ToastKind::Info, format!("Found {n} certificate(s)"), detail, cx);
        }
    }

    // ----------------------------------------------------- watermark / bates

    pub(crate) fn execute_watermark(&mut self, cx: &mut Context<Self>) {
        let f = &self.state.modal_form;
        if f.watermark_text.trim().is_empty() {
            self.toast(ToastKind::Warning, "Enter watermark text", None, cx);
            return;
        }
        let opts = pdf_engine::WatermarkOptions {
            text: f.watermark_text.clone(),
            opacity: f.watermark_opacity.clamp(0.02, 1.0),
            font_size: f.watermark_font_size.clamp(6.0, 400.0),
            rotation_deg: f.watermark_rotation,
            ..Default::default()
        };
        if self
            .edit_tab("Watermark", cx, |doc| pdf_engine::pages::add_watermark(&mut doc.doc, &opts))
            .is_some()
        {
            self.state.active_modal = ModalKind::None;
            self.state.text_focus = None;
            self.toast(ToastKind::Success, "Watermark added", Some(opts.text), cx);
        }
    }

    pub(crate) fn execute_bates(&mut self, cx: &mut Context<Self>) {
        let f = &self.state.modal_form;
        let Ok(start) = f.bates_start_text.trim().parse::<u64>() else {
            self.toast(ToastKind::Warning, "Start number must be a whole number", None, cx);
            return;
        };
        let opts = pdf_engine::BatesOptions {
            prefix: f.bates_prefix.clone(),
            start_number: start,
            digits: f.bates_digits,
            position: f.bates_position.to_string(),
            ..Default::default()
        };
        let count = self.state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0) as u64;
        if self
            .edit_tab("Bates numbering", cx, |doc| pdf_engine::pages::add_bates_numbers(&mut doc.doc, &opts))
            .is_some()
        {
            self.state.active_modal = ModalKind::None;
            self.state.text_focus = None;
            let first = pdf_engine::pages::bates_label(&opts, 0);
            let last = pdf_engine::pages::bates_label(&opts, count.saturating_sub(1));
            self.toast(ToastKind::Success, "Bates numbers applied", Some(format!("{first} to {last}")), cx);
        }
    }

    // --------------------------------------------------------- export images

    pub(crate) fn execute_export_images(&mut self, cx: &mut Context<Self>) {
        if self.state.modal_form.modal_busy {
            return;
        }
        let Some(tab) = self.state.current_tab() else { return };
        let count = tab.page_infos.len();
        let f = &self.state.modal_form;
        let pages: Vec<usize> = if f.export_pages.trim().is_empty() {
            (0..count).collect()
        } else {
            match parse_page_ranges(&f.export_pages, count) {
                Ok(r) => r.into_iter().flat_map(|(a, b)| a..=b).collect(),
                Err(e) => return self.error("Invalid page range", e, cx),
            }
        };
        let dir = match f.export_dir.clone().or_else(|| tab.path.as_deref().and_then(Path::parent).map(Path::to_path_buf)) {
            Some(d) => d,
            None => match rfd::FileDialog::new().set_title("Output Folder").pick_folder_h() {
                Some(d) => d,
                None => return,
            },
        };
        let bytes = tab.doc.raw_bytes.clone();
        let stem = tab_stem(tab);
        let scale = f.export_dpi / 72.0;
        let jpeg = f.export_jpeg;
        let ext = if jpeg { "jpg" } else { "png" };
        let digits = count.to_string().len().max(2);
        self.state.modal_form.modal_busy = true;
        cx.spawn(async move |this, cx| {
            let dir_bg = dir.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut n = 0usize;
                    for p in pages {
                        let r = pdf_engine::render::render_page_from_bytes(&bytes, p, scale)
                            .map_err(|e| format!("Page {}: {e}", p + 1))?;
                        let img = image::RgbaImage::from_raw(r.width, r.height, r.rgba)
                            .ok_or_else(|| format!("Page {}: bad pixel buffer", p + 1))?;
                        let path = unique_path(&dir_bg, &format!("{stem}_page_{:0digits$}", p + 1), ext);
                        if jpeg {
                            image::DynamicImage::ImageRgba8(img).to_rgb8().save(&path)
                        } else {
                            img.save(&path)
                        }
                        .map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
                        n += 1;
                    }
                    Ok::<_, String>(n)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.modal_form.modal_busy = false;
                match result {
                    Ok(n) => {
                        this.state.active_modal = ModalKind::None;
                        this.state.text_focus = None;
                        this.toast(
                            ToastKind::Success,
                            format!("Exported {n} image(s)"),
                            Some(dir.display().to_string()),
                            cx,
                        );
                    }
                    Err(e) => this.error("Export failed", e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Construct a signer for the chosen source. May block on token login or Keychain prompts.
fn build_signer(
    source: &pdf_sign::CertificateSource,
    password: &str,
) -> Result<Box<dyn pdf_sign::PdfSigner>, String> {
    use pdf_sign::CertificateSource as S;
    match source {
        S::Pkcs11 { module_path, slot_id, key_id_hex, .. } => pdf_sign::Pkcs11Signer::from_token(
            module_path.clone(),
            *slot_id,
            key_id_hex,
            password.to_string(),
        )
        .map(|s| Box::new(s) as Box<dyn pdf_sign::PdfSigner>)
        .map_err(|e| e.to_string()),
        S::Pkcs12 { path } => pdf_sign::Pkcs12Signer::from_file(Path::new(path), password)
            .map(|s| Box::new(s) as Box<dyn pdf_sign::PdfSigner>)
            .map_err(|e| e.to_string()),
        #[cfg(target_os = "macos")]
        S::MacKeychain { identity_hash } => pdf_sign::KeychainSigner::from_identity_hash(identity_hash)
            .map(|s| Box::new(s) as Box<dyn pdf_sign::PdfSigner>)
            .map_err(|e| e.to_string()),
        #[cfg(not(target_os = "macos"))]
        S::MacKeychain { .. } => Err("Keychain identities are only available on macOS".into()),
    }
}
