use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use pdf_engine::{
    BatesOptions, FormFieldKind, NukeOptions, PdfDocument, PortfolioFlattenOptions,
    WatermarkOptions,
};
use pdf_sign::SignatureAppearance;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(
    name = "adobesucks",
    version,
    about = "adobesucks — Fast Native Rust GPUI PDF Editor & Adobe-Restriction Destroyer",
    long_about = "adobesucks — Fast native Rust PDF editor, viewer, and Adobe-restriction destroyer.\n\nRun with no subcommand (or pass PDF files) to launch the desktop GUI, or use a subcommand for fast headless CLI workflows (de-adobe, nuke, strip, xfa, flatten-portfolio, merge, split, info, and more)."
)]
pub struct Cli {
    /// Files to open in the GUI (when no subcommand is given)
    pub files: Vec<PathBuf>,

    /// Launch GUI in background without stealing focus (macOS)
    #[arg(long)]
    pub background: bool,

    /// Capture a screenshot of the GUI window to this PNG path and exit
    #[arg(long)]
    pub screenshot: Option<PathBuf>,

    /// Delay in ms before capturing screenshot
    #[arg(long, default_value_t = 900)]
    pub screenshot_delay_ms: u64,

    /// Initial window size in logical px, e.g. 1280x800
    #[arg(long, value_parser = parse_window_size)]
    pub window_size: Option<(f32, f32)>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

fn parse_window_size(s: &str) -> Result<(f32, f32), String> {
    let (w, h) = s.split_once(['x', 'X']).ok_or("expected WIDTHxHEIGHT, e.g. 1280x800")?;
    let w: f32 = w.trim().parse().map_err(|_| "invalid width")?;
    let h: f32 = h.trim().parse().map_err(|_| "invalid height")?;
    Ok((w, h))
}

fn parse_dpi(s: &str) -> Result<f32, String> {
    let dpi: f32 = s.trim().parse().map_err(|_| "invalid DPI number")?;
    if !dpi.is_finite() || dpi <= 0.0 || dpi > 1200.0 {
        return Err("DPI must be a finite number between 1 and 1200".into());
    }
    Ok(dpi)
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Auto-detect and remove all Adobe baggage (Portfolios, XFA, DRM/locks, and optionally Nuke)
    #[command(alias = "clean", alias = "unlock", alias = "liberate")]
    DeAdobe {
        /// One or more input PDF files
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Output PDF path (only valid with a single input; defaults to <stem>_clean.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Output directory for cleaned PDFs (useful for batch processing)
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Overwrite input files in place
        #[arg(long)]
        in_place: bool,
        /// Also run the full Nuke pipeline (clean rasterize + restore form fields & unsigned sigs)
        #[arg(long)]
        nuke: bool,
        /// Rasterization DPI when --nuke is enabled (default: 200)
        #[arg(long, default_value_t = 200.0, value_parser = parse_dpi)]
        dpi: f32,
        /// Keep the portfolio cover sheet page when flattening portfolios
        #[arg(long)]
        keep_cover: bool,
        /// Emit machine-readable JSON summary
        #[arg(long)]
        json: bool,
    },

    /// Inspect PDF metadata, security locks, XFA, portfolio, forms, and signatures
    Info {
        /// Input PDF file path
        input: PathBuf,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Strip all Adobe security restrictions, locks, DocMDP, UR3, and read-only flags (auto-converts XFA)
    Strip {
        /// One or more input PDF file paths
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Output PDF path (only valid with a single input; defaults to <stem>_unlocked.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Nuke PDF: clean rasterize while preserving signed sigs, then restore form fields & unsigned sig blocks (auto-converts XFA)
    Nuke {
        /// One or more input PDF file paths
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Output PDF path (only valid with a single input; defaults to <stem>_nuked.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Rasterization DPI (default: 200)
        #[arg(long, default_value_t = 200.0, value_parser = parse_dpi)]
        dpi: f32,
        /// Do not restore non-signed form fields after nuking
        #[arg(long)]
        no_restore_fields: bool,
        /// Do not restore unsigned signature blocks after nuking
        #[arg(long)]
        no_restore_sigs: bool,
    },

    /// Convert an Adobe dynamic XFA PDF into a standard interactive PDF
    Xfa {
        /// Input XFA PDF file path
        input: PathBuf,
        /// Output PDF path (defaults to <stem>_standard.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Flatten a PDF Portfolio into a single standard bookmarked PDF
    FlattenPortfolio {
        /// Input PDF Portfolio file path
        input: PathBuf,
        /// Output PDF path (defaults to <stem>_flattened.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Keep the portfolio cover sheet page instead of skipping it
        #[arg(long)]
        keep_cover: bool,
    },

    /// Merge multiple PDFs into a single PDF (auto-converts XFA XML documents to standard PDFs)
    Merge {
        /// Input PDF files to merge in order
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Output merged PDF path (defaults to <first_stem>_merged.pdf next to the first input)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Also flatten portfolios and strip restrictions on each input before merging
        #[arg(long)]
        de_adobe: bool,
        /// Also nuke the final merged PDF (clean rasterize + restore form fields & unsigned sigs)
        #[arg(long)]
        nuke: bool,
        /// Rasterization DPI when --nuke is enabled (default: 200)
        #[arg(long, default_value_t = 200.0, value_parser = parse_dpi)]
        dpi: f32,
    },

    /// Split a PDF by comma-separated 1-based page ranges (e.g. 1-3,4-6)
    Split {
        /// Input PDF file path
        input: PathBuf,
        /// Comma-separated 1-based page ranges (e.g. "1-3,4-6,8")
        #[arg(short, long)]
        ranges: String,
        /// Output directory for split PDF files
        #[arg(short, long)]
        out_dir: PathBuf,
    },

    /// Sign a PDF with PKCS#12 or inspect PKCS#11 / Keychain signing certificates
    Sign {
        /// Input PDF file path
        input: PathBuf,
        /// Output signed PDF path (defaults to <stem>_signed.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Path to a PKCS#12 (.p12 / .pfx) signing identity
        #[arg(long)]
        p12: Option<PathBuf>,
        /// Password for the PKCS#12 file
        #[arg(long)]
        password: Option<String>,
        /// Path to a PKCS#11 smartcard/CAC shared library module
        #[arg(long)]
        pkcs11_module: Option<String>,
        /// 0-based page index where the signature should be placed
        #[arg(long, default_value_t = 0)]
        page: usize,
        /// Reason for signing
        #[arg(long)]
        reason: Option<String>,
        /// Signing location
        #[arg(long)]
        location: Option<String>,
        /// Existing unsigned signature field name to sign
        #[arg(long)]
        field: Option<String>,
        /// List available PKCS#11 / Keychain certificates and exit
        #[arg(long)]
        list_certs: bool,
    },

    /// List discovered CAC/PKCS#11 modules, smartcard certificates, and macOS Keychain identities
    Certs,

    /// Apply a diagonal text watermark across all pages
    Watermark {
        /// Input PDF file path
        input: PathBuf,
        /// Output PDF path (defaults to <stem>_watermarked.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Watermark text
        text: String,
        /// Font size in points
        #[arg(long, default_value_t = 48.0)]
        font_size: f32,
        /// Opacity between 0.0 and 1.0
        #[arg(long, default_value_t = 0.25)]
        opacity: f32,
    },

    /// Apply sequential Bates numbering across all pages
    Bates {
        /// Input PDF file path
        input: PathBuf,
        /// Output PDF path (defaults to <stem>_bates.pdf)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Prefix string (e.g. "DOC-")
        #[arg(long, default_value = "DOC-")]
        prefix: String,
        /// Starting sequence number
        #[arg(long, default_value_t = 1)]
        start: u64,
    },

    /// Render a single PDF page to a PNG image
    Render {
        /// Input PDF file path
        input: PathBuf,
        /// 0-based page index to render
        #[arg(short, long, default_value_t = 0)]
        page: usize,
        /// Output PNG file path
        #[arg(short, long)]
        output: PathBuf,
        /// Render scale factor (1.0 = 72 DPI, 2.0 = 144 DPI)
        #[arg(long, default_value_t = 2.0)]
        scale: f32,
    },

    /// Generate all sample test fixture PDFs into a directory
    GenFixtures {
        /// Target output directory for generated fixture PDFs
        #[arg(short, long, default_value = "./fixtures")]
        out_dir: PathBuf,
    },

    /// Install the `adobesucks` CLI symlink onto PATH (auto-detects Homebrew, /usr/local/bin, or ~/.local/bin)
    InstallCli {
        /// Explicit target bin directory (e.g. /opt/homebrew/bin or ~/.local/bin)
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Overwrite an existing regular (non-symlink) file at the target path
        #[arg(long)]
        force: bool,
    },

    /// Check GitHub Releases for a newer version of `adobesucks` and automatically install it
    Update {
        /// Only check for updates without downloading or installing
        #[arg(long)]
        check: bool,
    },

    /// Install system file explorer context-menu / Quick Action options for PDF files
    InstallExplorer {
        /// Enable all PDF file explorer actions (open, merge, nuke, unlock)
        #[arg(long)]
        all: bool,
        /// Enable "Open with adobesucks"
        #[arg(long)]
        open: bool,
        /// Enable "Merge PDFs with adobesucks"
        #[arg(long)]
        merge: bool,
        /// Enable "Nuke PDF with adobesucks"
        #[arg(long)]
        nuke: bool,
        /// Enable "Remove Locks with adobesucks"
        #[arg(long)]
        unlock: bool,
        /// Override target services directory (advanced / testing)
        #[arg(long)]
        dir: Option<PathBuf>,
    },

    /// Remove all `adobesucks` system file explorer context-menu / Quick Action options
    UninstallExplorer {
        /// Override target services directory (advanced / testing)
        #[arg(long)]
        dir: Option<PathBuf>,
    },
}

/// Helper to derive `<parent>/<stem><suffix>.pdf` when `--output` is omitted.
fn default_output_path(input: &Path, suffix: &str) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!("{stem}{suffix}.pdf"))
}

/// Parse comma-separated 1-based page ranges like `"1-3,4-6,9"` into `(start, end)` pairs.
fn parse_page_ranges(spec: &str, max_pages: usize) -> Result<Vec<(usize, usize)>> {
    let mut ranges = Vec::new();
    for raw_part in spec.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        let (start, end) = if let Some((a, b)) = part.split_once('-') {
            let s: usize = a
                .trim()
                .parse()
                .with_context(|| format!("Invalid range start in '{part}'"))?;
            let e: usize = b
                .trim()
                .parse()
                .with_context(|| format!("Invalid range end in '{part}'"))?;
            (s, e)
        } else {
            let p: usize = part
                .parse()
                .with_context(|| format!("Invalid page number '{part}'"))?;
            (p, p)
        };

        if start == 0 || end == 0 || start > end || end > max_pages {
            bail!(
                "Page range '{part}' is out of bounds (document has {max_pages} pages, 1-based)"
            );
        }
        ranges.push((start, end));
    }

    if ranges.is_empty() {
        bail!("No valid page ranges provided in '{spec}'");
    }
    Ok(ranges)
}

#[derive(Serialize)]
struct DeAdobeSummary {
    input: PathBuf,
    output: Option<PathBuf>,
    actions: Vec<String>,
    pages: usize,
    portfolio_flattened: bool,
    xfa_converted: bool,
    restrictions_stripped: bool,
    nuked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Run automatic de-Adobeing on an already-loaded `PdfDocument` (portfolio flatten -> XFA convert -> strip restrictions -> optional nuke).
fn de_adobe_document(
    mut doc: PdfDocument,
    keep_cover: bool,
    run_nuke: bool,
    dpi: f32,
) -> Result<(PdfDocument, Vec<String>, bool, bool, bool, bool)> {
    let mut actions = Vec::new();
    let mut portfolio_flattened = false;
    let mut xfa_converted = false;
    let mut restrictions_stripped = false;
    let mut nuked = false;

    // 1. Portfolio flattening (also recursively converts embedded XFA).
    let port = doc.inspect_portfolio();
    if port.is_portfolio && !port.embedded_files.is_empty() {
        let opts = PortfolioFlattenOptions {
            skip_cover_sheet: !keep_cover,
            ..Default::default()
        };
        let (bytes, rep) = pdf_engine::portfolio::flatten_portfolio(&doc.doc, &opts)?;
        doc = PdfDocument::from_bytes(bytes)?;
        portfolio_flattened = true;
        actions.push(format!(
            "Flattened portfolio ({} files -> {} pages, {} bookmarks)",
            rep.files_flattened, rep.total_pages, rep.bookmarks_created
        ));
    }

    // 2. XFA conversion.
    let xfa = doc.inspect_xfa();
    if xfa.is_xfa {
        let (bytes, rep) = pdf_engine::xfa::convert_xfa_to_standard_pdf(&doc.doc)?;
        doc = PdfDocument::from_bytes(bytes)?;
        xfa_converted = true;
        actions.push(format!(
            "Converted XFA -> standard PDF ({} pages, {} form fields)",
            rep.pages_generated, rep.form_fields_created
        ));
    }

    // 3. Strip security restrictions / locks / DRM.
    let sec = doc.inspect_security();
    if sec.has_any_restrictions() {
        let rep = doc.strip_all_restrictions()?;
        restrictions_stripped = true;
        actions.push(format!(
            "Stripped restrictions (encrypt={}, perms={}, locks={}, readonly_unlocked={})",
            rep.removed_encryption,
            rep.removed_perms_dict,
            rep.removed_lock_dicts,
            rep.unlocked_readonly_fields
        ));
    }

    // 4. Optional Nuke pipeline.
    if run_nuke {
        let opts = NukeOptions {
            dpi,
            ..Default::default()
        };
        let (nuked_doc, rep) = pdf_engine::nuke::nuke_document(&doc, &opts)?;
        doc = nuked_doc;
        nuked = true;
        actions.push(format!(
            "Nuked @ {:.0} DPI ({} pages, {} signed sigs preserved, {} fields & {} unsigned sigs restored)",
            dpi,
            rep.pages_nuked,
            rep.signed_signatures_preserved,
            rep.form_fields_restored,
            rep.unsigned_signatures_restored
        ));
    }

    if actions.is_empty() {
        actions.push("Document was already clean (no Adobe restrictions, XFA, or portfolio detected)".into());
    }

    Ok((
        doc,
        actions,
        portfolio_flattened,
        xfa_converted,
        restrictions_stripped,
        nuked,
    ))
}

#[derive(Serialize)]
struct InfoJsonOutput {
    file: PathBuf,
    metadata: pdf_engine::DocumentMetadata,
    page_count: usize,
    security: pdf_engine::SecurityReport,
    xfa: pdf_engine::XfaInfo,
    portfolio: pdf_engine::PortfolioInfo,
    form_fields_total: usize,
    form_fields_signed_signatures: usize,
    form_fields_unsigned_signatures: usize,
    form_fields_other: usize,
    annotations_count: usize,
    signatures: Vec<pdf_sign::SignatureInspection>,
}

fn print_discovered_certs(explicit_pkcs11_module: Option<&str>) {
    println!("=== PKCS#11 / Smartcard (CAC) Modules ===");
    let mut modules = pdf_sign::pkcs11::discover_pkcs11_modules();
    if let Some(m) = explicit_pkcs11_module {
        if !modules.iter().any(|existing| existing == m) {
            modules.insert(0, m.to_string());
        }
    }

    if modules.is_empty() {
        println!("  No PKCS#11 modules discovered on this system.");
    } else {
        for module in &modules {
            println!("  Module: {module}");
            match pdf_sign::pkcs11::list_pkcs11_certificates(module) {
                Ok(certs) if certs.is_empty() => {
                    println!("    (no certificates / no token inserted)");
                }
                Ok(certs) => {
                    for cert in certs {
                        println!(
                            "    - CN={} | Issuer={} | Serial={} | Valid {}..={}",
                            cert.subject_cn,
                            cert.issuer_cn,
                            cert.serial_hex,
                            cert.not_before,
                            cert.not_after
                        );
                    }
                }
                Err(err) => {
                    println!("    (error enumerating module: {err})");
                }
            }
        }
    }

    println!("\n=== macOS Keychain Signing Identities ===");
    match pdf_sign::keychain::list_keychain_identities() {
        Ok(ids) if ids.is_empty() => {
            println!("  No Keychain signing identities found.");
        }
        Ok(ids) => {
            for cert in ids {
                let tag = if cert.is_cac_or_smartcard {
                    " [CAC/Smartcard]"
                } else {
                    ""
                };
                println!(
                    "  - CN={}{} | Issuer={} | Serial={} | Valid {}..={}",
                    cert.subject_cn,
                    tag,
                    cert.issuer_cn,
                    cert.serial_hex,
                    cert.not_before,
                    cert.not_after
                );
            }
        }
        Err(err) => {
            println!("  (error querying Keychain: {err})");
        }
    }
}

pub fn run_command(cmd: Commands) -> Result<()> {
    match cmd {
        Commands::DeAdobe {
            inputs,
            output,
            out_dir,
            in_place,
            nuke,
            dpi,
            keep_cover,
            json,
        } => {
            if inputs.len() > 1 && output.is_some() {
                bail!("--output cannot be used with multiple input files; use --out-dir or --in-place");
            }
            if output.is_some() && out_dir.is_some() {
                bail!("--output cannot be combined with --out-dir");
            }
            if in_place && (output.is_some() || out_dir.is_some()) {
                bail!("--in-place cannot be combined with --output or --out-dir");
            }
            if let Some(dir) = &out_dir {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("Failed to create output directory: {}", dir.display()))?;
            }

            let mut used_outputs = std::collections::HashSet::<PathBuf>::new();
            let mut summaries = Vec::with_capacity(inputs.len());
            let mut had_error = false;

            for (idx, input) in inputs.iter().enumerate() {
                let out_path = if in_place {
                    input.clone()
                } else if let Some(explicit) = &output {
                    explicit.clone()
                } else if let Some(dir) = &out_dir {
                    let stem = input
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("document");
                    unique_output_path(dir, stem, "_clean", &mut used_outputs)
                } else {
                    let parent = input.parent().unwrap_or_else(|| Path::new("."));
                    let stem = input
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("document");
                    unique_output_path(parent, stem, "_clean", &mut used_outputs)
                };

                let result: Result<DeAdobeSummary> = (|| {
                    let doc = PdfDocument::open(input)
                        .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
                    let original_bytes = doc.raw_bytes.clone();
                    let (
                        mut cleaned,
                        actions,
                        portfolio_flattened,
                        xfa_converted,
                        restrictions_stripped,
                        nuked,
                    ) = de_adobe_document(doc, keep_cover, nuke, dpi)?;

                    let modified =
                        portfolio_flattened || xfa_converted || restrictions_stripped || nuked;

                    if modified {
                        if in_place {
                            let bytes = cleaned.sync_bytes()?;
                            write_file_atomic(&out_path, bytes.as_slice(), idx)?;
                        } else {
                            cleaned.save(Some(&out_path))?;
                        }
                    } else if !in_place {
                        // Preserve exact original bytes (including signatures) when already clean.
                        std::fs::write(&out_path, original_bytes.as_slice()).with_context(|| {
                            format!("Failed to copy clean PDF to {}", out_path.display())
                        })?;
                    }

                    let pages = cleaned.page_count();
                    Ok(DeAdobeSummary {
                        input: input.clone(),
                        output: Some(out_path.clone()),
                        actions,
                        pages,
                        portfolio_flattened,
                        xfa_converted,
                        restrictions_stripped,
                        nuked,
                        error: None,
                    })
                })();

                match result {
                    Ok(summary) => {
                        if !json {
                            let target_display = summary
                                .output
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| input.display().to_string());
                            println!(
                                "De-Adobed {} -> {} ({} pages)",
                                input.display(),
                                target_display,
                                summary.pages
                            );
                            for action in &summary.actions {
                                println!("  • {action}");
                            }
                        }
                        summaries.push(summary);
                    }
                    Err(err) => {
                        had_error = true;
                        let msg = format!("{err:#}");
                        if !json {
                            eprintln!("Error processing {}: {msg}", input.display());
                        }
                        summaries.push(DeAdobeSummary {
                            input: input.clone(),
                            output: None,
                            actions: Vec::new(),
                            pages: 0,
                            portfolio_flattened: false,
                            xfa_converted: false,
                            restrictions_stripped: false,
                            nuked: false,
                            error: Some(msg),
                        });
                    }
                }
            }

            if json {
                println!("{}", serde_json::to_string_pretty(&summaries)?);
            }
            if had_error {
                bail!("One or more files failed during de-adobe");
            }
        }

        Commands::Info { input, json } => {
            let doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
            let metadata = doc.metadata();
            let page_count = doc.page_count();
            let security = doc.inspect_security();
            let xfa = doc.inspect_xfa();
            let portfolio = doc.inspect_portfolio();
            let fields = doc.form_fields();
            let annotations = doc.annotations(None);
            let signatures = pdf_sign::inspect_signatures(&doc.raw_bytes).unwrap_or_default();

            let signed_sigs = fields
                .iter()
                .filter(|f| f.kind == FormFieldKind::Signature && f.is_signed)
                .count();
            let unsigned_sigs = fields
                .iter()
                .filter(|f| f.kind == FormFieldKind::Signature && !f.is_signed)
                .count();
            let other_fields = fields
                .iter()
                .filter(|f| f.kind != FormFieldKind::Signature)
                .count();

            if json {
                let payload = InfoJsonOutput {
                    file: input,
                    metadata,
                    page_count,
                    security,
                    xfa,
                    portfolio,
                    form_fields_total: fields.len(),
                    form_fields_signed_signatures: signed_sigs,
                    form_fields_unsigned_signatures: unsigned_sigs,
                    form_fields_other: other_fields,
                    annotations_count: annotations.len(),
                    signatures,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!("File: {}", input.display());
                println!(
                    "PDF Version: {} | Pages: {} | Size: {} bytes",
                    metadata.pdf_version, page_count, metadata.file_size_bytes
                );
                if let Some(title) = &metadata.title {
                    println!("Title: {title}");
                }
                if let Some(author) = &metadata.author {
                    println!("Author: {author}");
                }
                if let Some(creator) = &metadata.creator {
                    println!("Creator: {creator}");
                }
                if let Some(producer) = &metadata.producer {
                    println!("Producer: {producer}");
                }

                println!("\nSecurity:");
                println!("  Has Restrictions: {}", security.has_any_restrictions());
                println!("  Encrypted: {}", security.is_encrypted);
                println!("  DocMDP Lock: {}", security.has_doc_mdp_lock);
                println!("  Usage Rights (UR3): {}", security.has_usage_rights_drm);
                println!("  FieldMDP Locks: {}", security.has_field_mdp_locks);
                println!(
                    "  Locked Signature Fields: {}",
                    security.locked_signature_fields.len()
                );
                println!("  Read-Only Form Fields: {}", security.readonly_form_fields);

                println!("\nXFA:");
                println!(
                    "  Is XFA: {} (Dynamic: {}) | Packets: {:?} | Fields: {}",
                    xfa.is_xfa, xfa.is_dynamic_xfa, xfa.packet_names, xfa.field_count
                );

                println!("\nPortfolio:");
                println!(
                    "  Is Portfolio: {} (Collection Dict: {}) | Embedded Files: {}",
                    portfolio.is_portfolio,
                    portfolio.has_collection_dict,
                    portfolio.embedded_files.len()
                );
                for ef in &portfolio.embedded_files {
                    println!(
                        "    - {} ({} bytes, pdf={})",
                        ef.name, ef.size_bytes, ef.is_pdf
                    );
                }

                println!("\nForm Fields & Annotations:");
                println!(
                    "  Form Fields: {} total ({} regular, {} signed sigs, {} unsigned sigs)",
                    fields.len(),
                    other_fields,
                    signed_sigs,
                    unsigned_sigs
                );
                println!("  Annotations: {}", annotations.len());

                println!("\nSignatures ({}):", signatures.len());
                for sig in &signatures {
                    println!(
                        "  - {} (page {}, signed={}, status={:?}, signer={})",
                        sig.field_name,
                        sig.page_index + 1,
                        sig.is_signed,
                        sig.status,
                        sig.signer_name.as_deref().unwrap_or("n/a")
                    );
                }
            }
        }

        Commands::Strip { inputs, output } => {
            if inputs.len() > 1 && output.is_some() {
                bail!("--output cannot be used with multiple input files");
            }
            for input in &inputs {
                let mut doc = PdfDocument::open(input)
                    .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
                let mut xfa_converted = false;
                if doc.inspect_xfa().is_xfa {
                    let (bytes, rep) = pdf_engine::xfa::convert_xfa_to_standard_pdf(&doc.doc)?;
                    doc = PdfDocument::from_bytes(bytes)?;
                    xfa_converted = true;
                    println!(
                        "Auto-converted Adobe XFA -> standard PDF ({} pages, {} fields)",
                        rep.pages_generated, rep.form_fields_created
                    );
                }
                let report = doc.strip_all_restrictions()?;
                let out_path = output
                    .clone()
                    .unwrap_or_else(|| default_output_path(input, "_unlocked"));
                doc.save(Some(&out_path))?;

                println!("Stripped restrictions -> {}", out_path.display());
                if xfa_converted {
                    println!("  Converted XFA: true");
                }
                println!("  Removed Encryption: {}", report.removed_encryption);
                println!("  Removed /Perms Dict: {}", report.removed_perms_dict);
                println!("  Removed DocMDP: {}", report.removed_doc_mdp);
                println!("  Removed Usage Rights (UR3): {}", report.removed_usage_rights);
                println!("  Removed /Lock Dicts: {}", report.removed_lock_dicts);
                println!("  Removed FieldMDP: {}", report.removed_field_mdp);
                println!("  Unlocked Read-Only Fields: {}", report.unlocked_readonly_fields);
                for note in &report.notes {
                    println!("  Note: {note}");
                }
            }
        }

        Commands::Nuke {
            inputs,
            output,
            dpi,
            no_restore_fields,
            no_restore_sigs,
        } => {
            if inputs.len() > 1 && output.is_some() {
                bail!("--output cannot be used with multiple input files");
            }
            for input in &inputs {
                let mut doc = PdfDocument::open(input)
                    .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
                if doc.inspect_xfa().is_xfa {
                    let (bytes, rep) = pdf_engine::xfa::convert_xfa_to_standard_pdf(&doc.doc)?;
                    doc = PdfDocument::from_bytes(bytes)?;
                    println!(
                        "Auto-converted Adobe XFA -> standard PDF ({} pages, {} fields)",
                        rep.pages_generated, rep.form_fields_created
                    );
                }
                let out_path = output
                    .clone()
                    .unwrap_or_else(|| default_output_path(input, "_nuked"));
                let opts = NukeOptions {
                    dpi,
                    output_path: Some(out_path.clone()),
                    restore_form_fields: !no_restore_fields,
                    restore_unsigned_signatures: !no_restore_sigs,
                    ..Default::default()
                };
                let (nuked_bytes, report) =
                    pdf_engine::nuke::nuke_pdf_bytes(&doc.raw_bytes, Some(input), &opts)?;
                std::fs::write(&out_path, nuked_bytes)?;
                println!("Nuked PDF -> {}", out_path.display());
                println!("  Pages Nuked: {}", report.pages_nuked);
                println!(
                    "  Signed Signatures Preserved: {}",
                    report.signed_signatures_preserved
                );
                println!(
                    "  Unsigned Signatures Restored: {}",
                    report.unsigned_signatures_restored
                );
                println!(
                    "  Form Fields Restored: {} ({} values restored)",
                    report.form_fields_restored, report.field_values_restored
                );
                for warn in &report.warnings {
                    println!("  Warning: {warn}");
                }
            }
        }

        Commands::Xfa { input, output } => {
            let doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open XFA PDF: {}", input.display()))?;
            let (out_bytes, report) = pdf_engine::xfa::convert_xfa_to_standard_pdf(&doc.doc)?;
            let out_path = output.unwrap_or_else(|| default_output_path(&input, "_standard"));
            std::fs::write(&out_path, out_bytes)?;

            println!("Converted XFA to Standard PDF -> {}", out_path.display());
            println!("  Pages Generated: {}", report.pages_generated);
            println!(
                "  Static Elements Rendered: {}",
                report.static_elements_rendered
            );
            println!("  Form Fields Created: {}", report.form_fields_created);
            println!("  Data Values Bound: {}", report.data_values_bound);
            for warn in &report.warnings {
                println!("  Warning: {warn}");
            }
        }

        Commands::FlattenPortfolio {
            input,
            output,
            keep_cover,
        } => {
            let doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open PDF Portfolio: {}", input.display()))?;
            let opts = PortfolioFlattenOptions {
                skip_cover_sheet: !keep_cover,
                ..Default::default()
            };
            let (out_bytes, report) = pdf_engine::portfolio::flatten_portfolio(&doc.doc, &opts)?;
            let out_path = output.unwrap_or_else(|| default_output_path(&input, "_flattened"));
            std::fs::write(&out_path, out_bytes)?;

            println!("Flattened PDF Portfolio -> {}", out_path.display());
            println!("  Files Flattened: {}", report.files_flattened);
            println!("  Total Pages: {}", report.total_pages);
            println!("  Bookmarks Created: {}", report.bookmarks_created);
            if !report.skipped_files.is_empty() {
                println!("  Skipped Files: {:?}", report.skipped_files);
            }
            for warn in &report.warnings {
                println!("  Warning: {warn}");
            }
        }

        Commands::Merge {
            inputs,
            output,
            de_adobe,
            nuke,
            dpi,
        } => {
            if inputs.is_empty() {
                bail!("At least one input PDF must be specified for merge");
            }
            let output = output.unwrap_or_else(|| {
                let first = &inputs[0];
                let mut candidate = default_output_path(first, "_merged");
                if candidate.exists() {
                    let parent = first.parent().unwrap_or_else(|| Path::new("."));
                    let stem = first
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("document");
                    for n in 2.. {
                        let next = parent.join(format!("{stem}_merged_{n}.pdf"));
                        if !next.exists() {
                            candidate = next;
                            break;
                        }
                    }
                }
                candidate
            });

            let mut docs = Vec::with_capacity(inputs.len());
            for path in &inputs {
                let mut loaded = PdfDocument::open(path)
                    .with_context(|| format!("Failed to open PDF: {}", path.display()))?;
                if de_adobe {
                    let (cleaned, actions, ..) = de_adobe_document(loaded, false, false, dpi)?;
                    println!("Prepared {}:", path.display());
                    for a in actions {
                        println!("  • {a}");
                    }
                    docs.push(cleaned.doc);
                } else {
                    if loaded.inspect_xfa().is_xfa {
                        let (bytes, rep) =
                            pdf_engine::xfa::convert_xfa_to_standard_pdf(&loaded.doc)?;
                        loaded = PdfDocument::from_bytes(bytes)?;
                        println!(
                            "Auto-converted Adobe XFA in {} ({} pages, {} fields)",
                            path.display(),
                            rep.pages_generated,
                            rep.form_fields_created
                        );
                    }
                    docs.push(loaded.doc);
                }
            }
            let mut merged = pdf_engine::pages::merge_documents(&docs)?;
            if nuke {
                let mut buf = Vec::new();
                merged.save_to(&mut buf)?;
                let opts = NukeOptions {
                    dpi,
                    output_path: Some(output.clone()),
                    ..Default::default()
                };
                let (nuked_bytes, rep) = pdf_engine::nuke::nuke_pdf_bytes(&buf, None, &opts)?;
                std::fs::write(&output, nuked_bytes)?;
                println!(
                    "Merged & nuked {} PDFs ({} pages @ {:.0} DPI, {} fields restored) -> {}",
                    inputs.len(),
                    rep.pages_nuked,
                    dpi,
                    rep.form_fields_restored,
                    output.display()
                );
            } else {
                let total_pages = merged.get_pages().len();
                merged.save(&output)?;
                println!(
                    "Merged {} PDFs ({} total pages) -> {}",
                    inputs.len(),
                    total_pages,
                    output.display()
                );
            }
        }

        Commands::Split {
            input,
            ranges,
            out_dir,
        } => {
            let doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
            let parsed_ranges = parse_page_ranges(&ranges, doc.page_count())?;
            let zero_based: Vec<(usize, usize)> = parsed_ranges
                .iter()
                .map(|&(start, end)| (start - 1, end - 1))
                .collect();
            let parts = pdf_engine::pages::split_document(&doc.doc, &zero_based)?;
            std::fs::create_dir_all(&out_dir)?;

            let stem = input
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("document");

            for (idx, (mut part_doc, (start, end))) in
                parts.into_iter().zip(parsed_ranges.iter()).enumerate()
            {
                let out_path =
                    out_dir.join(format!("{stem}_part{}_p{start}-{end}.pdf", idx + 1));
                part_doc.save(&out_path)?;
                println!("Wrote {} (pages {start}-{end})", out_path.display());
            }
        }

        Commands::Sign {
            input,
            output,
            p12,
            password,
            pkcs11_module,
            page,
            reason,
            location,
            field,
            list_certs,
        } => {
            if list_certs {
                print_discovered_certs(pkcs11_module.as_deref());
                return Ok(());
            }

            let out_path = output.unwrap_or_else(|| default_output_path(&input, "_signed"));
            let appearance = SignatureAppearance {
                page_index: page,
                rect: [48.0, 72.0, 288.0, 132.0],
                visible: true,
                reason,
                location,
                contact_info: None,
                field_name: field,
            };

            if let Some(p12_path) = p12 {
                let pwd = password.as_deref().unwrap_or("");
                let cert_info = pdf_sign::pkcs12::load_pkcs12_info(&p12_path, pwd)?;
                println!(
                    "Loaded PKCS#12 certificate: CN={} (Issuer: {})",
                    cert_info.subject_cn, cert_info.issuer_cn
                );
                println!(
                    "Prepared signature appearance for page {} (field={:?}) -> {}",
                    appearance.page_index,
                    appearance.field_name,
                    out_path.display()
                );
                bail!(
                    "Direct PKCS#12 signing backend is not yet wired into this build; use `adobesucks certs` to inspect certificates."
                );
            } else {
                println!(
                    "No --p12 keystore specified for signing {}. Available certificates:",
                    input.display()
                );
                print_discovered_certs(pkcs11_module.as_deref());
                println!(
                    "\nTarget output path: {} (page {}, field={:?})",
                    out_path.display(),
                    appearance.page_index,
                    appearance.field_name
                );
            }
        }

        Commands::Certs => {
            print_discovered_certs(None);
        }

        Commands::Watermark {
            input,
            output,
            text,
            font_size,
            opacity,
        } => {
            let mut doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
            let opts = WatermarkOptions {
                text,
                font_size,
                opacity,
                ..Default::default()
            };
            pdf_engine::pages::add_watermark(&mut doc.doc, &opts)?;
            let out_path = output.unwrap_or_else(|| default_output_path(&input, "_watermarked"));
            doc.save(Some(&out_path))?;
            println!("Applied watermark -> {}", out_path.display());
        }

        Commands::Bates {
            input,
            output,
            prefix,
            start,
        } => {
            let mut doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
            let opts = BatesOptions {
                prefix,
                start_number: start,
                ..Default::default()
            };
            pdf_engine::pages::add_bates_numbers(&mut doc.doc, &opts)?;
            let out_path = output.unwrap_or_else(|| default_output_path(&input, "_bates"));
            doc.save(Some(&out_path))?;
            println!("Applied Bates numbers -> {}", out_path.display());
        }

        Commands::Render {
            input,
            page,
            output,
            scale,
        } => {
            let doc = PdfDocument::open(&input)
                .with_context(|| format!("Failed to open PDF: {}", input.display()))?;
            let rendered = doc.render_page(page, scale)?;
            let img =
                image::RgbaImage::from_raw(rendered.width, rendered.height, rendered.rgba)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Rendered pixel buffer length mismatch for {}x{} image",
                            rendered.width,
                            rendered.height
                        )
                    })?;
            img.save(&output)
                .with_context(|| format!("Failed to write PNG: {}", output.display()))?;
            println!(
                "Rendered page {} ({}x{} px @ {:.2}x) -> {}",
                page,
                rendered.width,
                rendered.height,
                scale,
                output.display()
            );
        }

        Commands::GenFixtures { out_dir } => {
            let paths = pdf_engine::fixtures::write_all_fixtures(&out_dir)?;
            println!(
                "Generated {} sample PDF fixtures in {}:",
                paths.len(),
                out_dir.display()
            );
            for path in paths {
                println!("  - {}", path.display());
            }
        }

        Commands::InstallCli { dir, force } => {
            install_cli(dir.as_deref(), force)?;
        }

        Commands::Update { check } => {
            match pdf_ui::updater::check_and_install_update(!check) {
                Ok(pdf_ui::updater::UpdateOutcome::UpToDate { current }) => {
                    println!("adobesucks v{current} is already up to date.");
                }
                Ok(pdf_ui::updater::UpdateOutcome::UpdateAvailable {
                    current,
                    latest,
                    release_url,
                    asset_url,
                }) => {
                    println!("Update available: v{current} -> v{latest}");
                    println!("Release: {release_url}");
                    if asset_url.is_none() {
                        println!(
                            "Note: No pre-built archive matched this platform; download manually from the release page."
                        );
                    }
                }
                Ok(pdf_ui::updater::UpdateOutcome::Updated {
                    from,
                    to,
                    release_url,
                }) => {
                    println!("Updated adobesucks v{from} -> v{to}!");
                    println!("Release notes: {release_url}");
                }
                Err(err) => bail!("Update check failed: {err}"),
            }
        }

        Commands::InstallExplorer {
            all,
            open,
            merge,
            nuke,
            unlock,
            dir,
        } => {
            let opts = if all || (!open && !merge && !nuke && !unlock) {
                crate::explorer::ExplorerOptions::all()
            } else {
                crate::explorer::ExplorerOptions {
                    open,
                    merge,
                    nuke,
                    unlock,
                }
            };
            let installed = crate::explorer::install_explorer_actions(&opts, dir.as_deref())?;
            println!("Installed {} file explorer PDF action(s):", installed.len());
            for item in installed {
                println!("  • {item}");
            }
        }

        Commands::UninstallExplorer { dir } => {
            let removed = crate::explorer::uninstall_explorer_actions(dir.as_deref())?;
            if removed.is_empty() {
                println!("No adobesucks file explorer actions were installed.");
            } else {
                println!("Removed {} file explorer PDF action(s):", removed.len());
                for item in removed {
                    println!("  • {item}");
                }
            }
        }
    }

    Ok(())
}

fn unique_output_path(
    dir: &Path,
    stem: &str,
    suffix: &str,
    used: &mut std::collections::HashSet<PathBuf>,
) -> PathBuf {
    let first = dir.join(format!("{stem}{suffix}.pdf"));
    if used.insert(first.clone()) {
        return first;
    }
    for n in 2.. {
        let candidate = dir.join(format!("{stem}{suffix}_{n}.pdf"));
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

fn write_file_atomic(target: &Path, bytes: &[u8], seq: usize) -> Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".adobesucks_tmp_{}_{}.pdf",
        std::process::id(),
        seq
    ));
    std::fs::write(&tmp, bytes)
        .with_context(|| format!("Failed to write temporary file {}", tmp.display()))?;
    if let Err(err) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| {
            format!("Failed to atomically replace {}", target.display())
        });
    }
    Ok(())
}

fn install_cli(explicit_dir: Option<&Path>, force: bool) -> Result<()> {
    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    let source = std::fs::canonicalize(&exe).unwrap_or(exe);

    let target_dir = if let Some(dir) = explicit_dir {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("Failed to create target directory: {}", dir.display()))?;
        std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
    } else {
        let picked = pick_cli_install_dir()?;
        std::fs::canonicalize(&picked).unwrap_or(picked)
    };

    let link_path = target_dir.join(if cfg!(windows) {
        "adobesucks.exe"
    } else {
        "adobesucks"
    });

    if link_path == source
        || std::fs::canonicalize(&link_path).ok().as_deref() == Some(source.as_path())
    {
        println!("CLI is already installed at {}", link_path.display());
        return Ok(());
    }

    if let Ok(meta) = link_path.symlink_metadata() {
        if !meta.file_type().is_symlink() && !force {
            bail!(
                "Refusing to overwrite existing non-symlink file at {} (pass --force to replace it)",
                link_path.display()
            );
        }
        std::fs::remove_file(&link_path).with_context(|| {
            format!("Failed to replace existing file at {}", link_path.display())
        })?;
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&source, &link_path).with_context(|| {
            format!(
                "Failed to create symlink {} -> {}",
                link_path.display(),
                source.display()
            )
        })?;
    }
    #[cfg(not(unix))]
    {
        std::fs::copy(&source, &link_path).with_context(|| {
            format!(
                "Failed to copy {} -> {}",
                source.display(),
                link_path.display()
            )
        })?;
    }

    println!(
        "Installed `adobesucks` CLI at {} -> {}",
        link_path.display(),
        source.display()
    );

    let in_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|entry| entry == target_dir))
        .unwrap_or(false);
    if !in_path {
        println!(
            "Note: {} is not currently in your PATH. Add `export PATH=\"{}:$PATH\"` to your shell profile.",
            target_dir.display(),
            target_dir.display()
        );
    }

    Ok(())
}

fn pick_cli_install_dir() -> Result<PathBuf> {
    let candidates = ["/opt/homebrew/bin", "/usr/local/bin"];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_dir() && is_dir_writable(&p) {
            return Ok(p);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("HOME environment variable is not set; pass --dir"))?;
    let local_bin = home.join(".local/bin");
    std::fs::create_dir_all(&local_bin)
        .with_context(|| format!("Failed to create {}", local_bin.display()))?;
    Ok(local_bin)
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".adobesucks_write_probe_{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}
