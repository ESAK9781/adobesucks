<p align="center">
  <img src="assets/logo.png" alt="adobesucks logo" width="140" />
</p>

<h1 align="center">adobesucks</h1>

<p align="center">
  <strong>Fast, pure-Rust PDF Editor, CLI &amp; WebAssembly Studio — built to destroy Adobe restrictions.</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-Pure%20Rust-orange?style=flat-square&logo=rust" alt="Pure Rust" />
  <img src="https://img.shields.io/badge/Desktop-Native%20GPUI-blue?style=flat-square" alt="Native GPUI" />
  <img src="https://img.shields.io/badge/Browser-WebAssembly-654FF0?style=flat-square&logo=webassembly&logoColor=white" alt="WebAssembly" />
  <img src="https://img.shields.io/badge/CLI-Headless%20Automation-2ea44f?style=flat-square" alt="CLI" />
  <img src="https://img.shields.io/badge/Privacy-Zero%20Uploads-black?style=flat-square" alt="Zero Uploads" />
</p>

<p align="center">
  <strong>
    <a href="https://esak9781.github.io/adobesucks/">Live Site</a>
    &nbsp;&middot;&nbsp;
    <a href="https://esak9781.github.io/adobesucks/about/">About &amp; Downloads</a>
    &nbsp;&middot;&nbsp;
    <a href="https://esak9781.github.io/adobesucks/app.html">Launch WebAssembly Studio</a>
    &nbsp;&middot;&nbsp;
    <a href="https://github.com/ESAK9781/adobesucks/releases/latest">GitHub Releases</a>
  </strong>
</p>

---

`adobesucks` is an all-in-one PDF toolkit that runs natively on your desktop (GPUI), in your terminal (CLI), and 100% locally in your browser (WebAssembly — zero server uploads). It strips Adobe DRM/locks, converts Dynamic XFA forms into standard PDFs, flattens PDF Portfolios, nukes stubborn restricted files while preserving signed signatures and restoring fillable fields, and signs documents with CAC/PKCS#11 smartcards or macOS Keychain certificates.

## Features

- **Strip Restrictions (`strip` / `de-adobe`)**: Removes owner password restrictions, DocMDP / FieldMDP locks, Adobe UR3 usage-rights restrictions, and read-only field flags so you can edit, merge, print, and extract freely.
- **Nuke PDF (`nuke`)**: Cleanly rasterizes stubborn or broken PDFs into fresh pages while **preserving existing signed signature appearances**, then **automatically restores interactive form fields and unsigned signature blocks** on top.
- **Dynamic XFA &rarr; Standard PDF (`xfa`)**: Extracts and converts Adobe LiveCycle / Dynamic XFA forms into standard, universally readable interactive AcroForm PDFs.
- **PDF Portfolio Flattener (`flatten-portfolio`)**: Unpacks Adobe PDF Portfolios (embedded `/Collection` attachments) into a single standard bookmarked PDF, optionally skipping the Adobe cover sheet.
- **Page &amp; Document Tools**: Merge (with optional `--de-adobe` and `--nuke` pipelines), split by page ranges, reorder/delete/rotate pages, diagonal text watermarks, sequential Bates numbering, AcroForm editing, annotations, and high-DPI PNG page rendering.
- **CAC / PKCS#11 &amp; Keychain Signing (Desktop)**: Cryptographic PDF signing in the desktop GUI via hardware smartcards/CAC (PKCS#11), macOS Keychain identities, and PKCS#12, plus CLI certificate discovery (`adobesucks certs`).
- **Automatic Self-Updates**: Desktop builds automatically scan for and install new [GitHub Releases](https://github.com/ESAK9781/adobesucks/releases/latest) in the background, or you can update on demand via `adobesucks update`.

## Quick Start

### WebAssembly Studio (Browser / GitHub Pages)

Everything runs client-side in WebAssembly via `pdf-wasm` — files never leave your machine.

```bash
# Prerequisites (one-time)
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130

# Build the WASM bundle and sync static assets into web/
./scripts/build_wasm.sh

# Preview locally
python3 -m http.server 8080 -d web
```

Open `http://localhost:8080` in your browser. Pushes to `main` automatically build and deploy `web/` to GitHub Pages via [`.github/workflows/pages.yml`](.github/workflows/pages.yml).

### Desktop App + CLI (macOS)

```bash
./scripts/install_macos.sh
```

This builds the release binary, assembles `/Applications/adobesucks.app`, registers PDF file associations with macOS LaunchServices, automatically installs the `adobesucks` CLI symlink onto your `PATH`, and prompts to enable **Finder right-click Quick Actions** for PDF files (**Open**, **Merge**, **Nuke**, and **Remove Locks** — all of which automatically convert proprietary Adobe XFA XML forms to standard PDFs).

You can also pass non-interactive flags (`--all-finder-actions`, `--no-finder-actions`, `--finder-open`, `--finder-merge`, `--finder-nuke`, `--finder-unlock`) or manage file explorer context menus on macOS, Windows, and Linux anytime via the CLI:

```bash
adobesucks install-explorer --all            # or pick: --open --merge --nuke --unlock
adobesucks uninstall-explorer
```

You can also install or refresh the CLI symlink anytime with:

```bash
adobesucks install-cli
# or specify a custom bin directory:
adobesucks install-cli --dir ~/.local/bin
```

### Build from Source

```bash
cargo build --release -p adobesucks
./target/release/adobesucks --help
```

Run `adobesucks` with no subcommand (or pass one or more `.pdf` paths) to launch the native GPUI desktop editor.

## CLI Reference

### `de-adobe` (aliases: `clean`, `unlock`, `liberate`)

Auto-detects and removes all Adobe baggage in one pass: flattens Portfolios, converts Dynamic XFA, strips DRM/locks, and optionally runs Nuke.

```bash
# Clean a single file (writes form_clean.pdf)
adobesucks de-adobe form.pdf

# Clean using an alias with explicit output path
adobesucks liberate locked.pdf -o unlocked.pdf

# Batch clean multiple PDFs into an output directory with JSON summary
adobesucks clean *.pdf --out-dir ./cleaned --json

# Overwrite files in place and also run the Nuke pipeline at 200 DPI
adobesucks unlock report.pdf --in-place --nuke --dpi 200
```

### `nuke`

Cleanly rasterizes a PDF while preserving signed signatures, then restores non-signed form fields and unsigned signature blocks.

```bash
adobesucks nuke locked_form.pdf -o clean_form.pdf --dpi 200

# Skip restoring form fields or unsigned signature blocks if desired
adobesucks nuke locked_form.pdf --no-restore-fields --no-restore-sigs
```

### `strip`

Strips Adobe security restrictions, DocMDP/UR3 locks, and read-only field flags without rasterizing.

```bash
adobesucks strip restricted.pdf -o unrestricted.pdf
```

### `xfa`

Converts an Adobe Dynamic XFA PDF into a standard interactive AcroForm PDF.

```bash
adobesucks xfa dynamic_xfa_form.pdf -o standard_form.pdf
```

### `flatten-portfolio`

Flattens an Adobe PDF Portfolio into a single standard bookmarked PDF.

```bash
adobesucks flatten-portfolio packet_portfolio.pdf -o packet_flat.pdf

# Keep the portfolio cover sheet page
adobesucks flatten-portfolio packet_portfolio.pdf --keep-cover
```

### `merge`

Merges multiple PDFs in order, with optional per-file `--de-adobe` preprocessing and final `--nuke`.

```bash
adobesucks merge part1.pdf part2.pdf part3.pdf -o combined.pdf

# Auto-flatten portfolios, convert XFA, strip locks on each input, then nuke the result
adobesucks merge *.pdf -o packet_final.pdf --de-adobe --nuke --dpi 200
```

### `split`

Splits a PDF into separate files using comma-separated 1-based page ranges.

```bash
adobesucks split handbook.pdf --ranges "1-3,4-10,11" --out-dir ./chapters
```

### `info`

Inspects page count, metadata, encryption/DRM locks, XFA presence, portfolio status, form fields, and signatures.

```bash
adobesucks info document.pdf
adobesucks info document.pdf --json
```

### `watermark`

Applies a diagonal text watermark across all pages.

```bash
adobesucks watermark draft.pdf "CONFIDENTIAL" -o draft_wm.pdf --font-size 54 --opacity 0.2
```

### `bates`

Applies sequential Bates numbering across all pages.

```bash
adobesucks bates exhibit.pdf --prefix "EXH-" --start 100 -o exhibit_bates.pdf
```

### `render`

Renders a 0-based page index to a PNG image (`--scale 1.0` = 72 DPI, `2.0` = 144 DPI).

```bash
adobesucks render document.pdf --page 0 --scale 2.0 -o page1.png
```

### `certs`

Inspects available CAC/PKCS#11 smartcards and macOS Keychain signing identities (full interactive signing is available in the desktop GUI).

```bash
# List discovered PKCS#11 modules, smartcard certs, and Keychain identities
adobesucks certs
```

### `install-cli`

Installs the `adobesucks` symlink onto `PATH` (auto-detects `/opt/homebrew/bin`, `/usr/local/bin`, or `~/.local/bin`).

```bash
adobesucks install-cli
```

### `update`

Checks GitHub Releases for a newer version and updates `adobesucks` in place (desktop builds also check and install updates automatically in the background).

```bash
adobesucks update
```

## Workspace Architecture

| Crate / Path | Role |
| :--- | :--- |
| [`crates/pdf-engine`](crates/pdf-engine) | Pure-Rust PDF core: parsing, rendering (`hayro`), restriction stripping, Nuke pipeline, XFA conversion, portfolio flattening, merge/split/page ops, forms, annotations, watermarks, and Bates numbering. |
| [`crates/pdf-sign`](crates/pdf-sign) | Cryptographic PDF signing &amp; verification: PKCS#12, PKCS#11 smartcard/CAC support, macOS Keychain discovery, and signature appearance generation. |
| [`crates/pdf-ui`](crates/pdf-ui) | Native GPU-accelerated desktop editor &amp; viewer built with GPUI. |
| [`crates/pdf-wasm`](crates/pdf-wasm) | `wasm-bindgen` bindings exposing `pdf-engine` directly to the browser with zero server round-trips. |
| [`crates/app`](crates/app) | Unified `adobesucks` binary combining the GPUI desktop app and full headless CLI. |
| [`web/`](web) | Static WebAssembly Studio frontend deployed to GitHub Pages. |

## Testing

Run the full workspace test suite:

```bash
cargo test --workspace
```
