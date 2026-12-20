# adobesucks — Lightweight Rust GPUI PDF Editor & Power Tool

> A fast, native, zero-bloat Rust + GPUI desktop PDF viewer, editor, and Adobe-restriction destroyer.

---

## 1. Vision & Philosophy

Adobe Acrobat is bloated, slow, subscription-locked, and enforces artificial restrictions (post-signature locks, XFA-only XML wrappers, nested PDF Portfolios, usage-rights DRM). **adobesucks** is a lightweight, GPU-accelerated desktop app built in pure Rust (`gpui` + `hayro` + `lopdf` + `pdf-writer`) that:

1. **Feels immediately familiar to Acrobat users** (thumbnail rail, top compact tool ribbon, right properties inspector, `Cmd+F` search, `Cmd+S` save, `Cmd+Shift+P` / `Cmd+K` command palette).
2. **Minimizes keypresses** — single-key tool switching (`V` select, `H` highlight, `T` text, `N` note, `S` sign, `R` redact, `P` hand/pan, `Z` zoom), fuzzy Command Palette (`Cmd+K`), smart contextual banners (auto-detects XFA, Portfolios, and Security Locks on open and offers 1-click fix), and quick action pills.
3. **Destroys Adobe garbage** with surgical, reliable pipelines:
   - **Strip All Restrictions**: Removes `/Encrypt` (owner-password / permission restrictions), `/Perms` (`DocMDP`, `UR3`), `FieldMDP`, `/Lock` dicts on signature fields, and read-only `/Ff` bits so locked documents become editable again.
   - **Nuke PDF**: Extracts all AcroForm fields (values, types, rects, options, flags) and separates already-signed signatures from unsigned signature blocks; clears all non-signed form fields while preserving already-signed signature visuals; rasterizes/prints every page to a brand-new clean PDF in the same directory (`<stem>_nuked.pdf`) stripping all Adobe baggage; then re-injects every original form field with its previous value AND every unsigned signature block!
   - **XFA-to-Standard-PDF**: Parses Adobe XFA XML (`template`, `datasets`, `form`, `config`) embedded inside `/AcroForm /XFA` and renders a clean, standard multi-page PDF with vector text, layout, borders, and interactive AcroForm fields populated from `<datasets>`.
   - **Portfolio Flattener**: Detects PDF Portfolios (`/Collection`, `/Names /EmbeddedFiles`, `/AF`), extracts all embedded PDFs (recursively), images, and text attachments, and flattens them into a single standard multi-page PDF with bookmarks for each source document.
   - **CAC / Certificate Signing**: Signs PDFs with PKCS#11 smartcards/CACs (via `cryptoki`), PKCS#12/PFX files, or macOS Keychain identities using standard `adbe.pkcs7.detached` CMS signatures, incremental updates, visible signature appearances, and full signature verification.
   - **Full Editing & Power Features**: Merge, Split, Extract, Reorder, Rotate, Delete, Insert blank/image/PDF pages, Crop, Watermark, Bates Numbering, Form Filling & Field Creation, Annotations (Highlight, Underline, Strikethrough, Sticky Note, Free Text, Ink, Shapes, Stamps, Redaction burn-in), Reading Modes (Light, Dark UI, Sepia/Invert Page), Full-Text Search, Bookmarks/Outline, Metadata Editor, and Batch CLI.

---

## 2. Workspace Architecture

```
adobesucks/
├── Cargo.toml                  # Workspace manifest
├── DESIGN.md                   # This document
├── crates/
│   ├── pdf-engine/             # Pure-Rust PDF core, rendering, editing, strip, nuke, XFA, portfolio
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs          # Public API, PdfDocument, shared types & error definitions
│   │       ├── render.rs       # High-DPI page & thumbnail rasterization via hayro
│   │       ├── text.rs         # Text extraction, character/word bounding boxes, full-text search
│   │       ├── security.rs     # Security inspection & Strip All Restrictions engine
│   │       ├── pages.rs        # Merge, split, extract, reorder, rotate, delete, insert, crop, watermark, Bates
│   │       ├── forms.rs        # AcroForm extraction, editing, field creation, signature block detection
│   │       ├── annotations.rs  # Read/write/flatten annotations & redaction burn-in
│   │       ├── nuke.rs         # The Nuke pipeline (extract -> clean render -> rebuild PDF -> restore fields & unsigned sigs)
│   │       ├── xfa.rs          # XFA XML parser, layout engine & standard PDF + AcroForm generator
│   │       ├── portfolio.rs    # PDF Portfolio detection, recursive extraction & flattening with bookmarks
│   │       └── fixtures.rs     # Programmatic PDF test fixture generator (locked, signed, XFA, portfolio, forms)
│   ├── pdf-sign/               # CAC/PKCS#11, PKCS#12, macOS Keychain, CMS/PKCS#7 PDF signing & verification
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs          # Signer trait, SignOptions, SignatureAppearance, SignatureInfo
│   │       ├── pkcs11.rs       # CAC / Smartcard discovery & signing via cryptoki
│   │       ├── pkcs12.rs       # PFX / P12 keystore signing
│   │       ├── keychain.rs     # macOS Keychain / Security.framework identity discovery & signing
│   │       ├── cms_builder.rs  # RFC 5652 CMS SignedData (adbe.pkcs7.detached) builder & verifier
│   │       └── pdf_embed.rs    # PDF incremental update ByteRange/Contents embedding + visible appearance stream
│   ├── pdf-ui/                 # GPUI desktop UI components, views, theme, overlays, modals
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs          # App bootstrap, window creation, background/headless screenshot mode
│   │       ├── theme.rs        # Sleek dark/light theme tokens, colors, typography, spacing
│   │       ├── state.rs        # DocumentTab, WorkspaceState, Undo/Redo, ToolMode, ZoomMode
│   │       ├── canvas.rs       # GPU-accelerated continuous/single/facing PDF viewport & async tile cache
│   │       ├── overlays.rs     # Interactive form fields, annotations, text selection, search highlights, sig placement
│   │       ├── sidebar.rs      # Left rail: Thumbnails (drag/rotate/delete), Outline, Attachments, Signatures/Locks
│   │       ├── inspector.rs    # Right panel: Properties, Metadata, Form Fields list, Document Health
│   │       ├── toolbar.rs      # Compact Acrobat-familiar top ribbon + contextual smart banners (XFA/Portfolio/Locked)
│   │       ├── palette.rs      # Fuzzy Command Palette (Cmd+K) & Keyboard Shortcuts overlay (?)
│   │       ├── modals.rs       # Nuke, Merge, Split, Sign (CAC/PFX), Watermark/Bates, Export modals + Toasts
│   │       └── platform.rs     # macOS background non-focus-stealing window & screenshot capture support
│   └── app/                    # Thin binary crate: launches GPUI GUI or runs CLI subcommands
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs         # CLI arg dispatch (--background, --screenshot, subcommands, or GUI)
│           └── cli.rs          # Full CLI (strip, nuke, xfa, flatten-portfolio, merge, split, sign, info, render)
```

---

## 3. Core Technical Designs

### 3.1 Security Stripper (`pdf-engine/src/security.rs`)
Inspects and reports every restriction on a PDF:
- `/Encrypt` dictionary in trailer (RC4-40/128, AES-128/256, `/P` permission bitmask, owner password vs user password).
- `/Root /Perms` dictionary: `/DocMDP` (Certifying signature lock), `/UR` / `/UR3` (Adobe Reader Usage Rights DRM).
- Signature field `/Lock` dictionaries (`/Action /All`, `/Include`, `/Exclude`) and `/TransformMethod /FieldMDP` inside signature `/Reference` arrays.
- Form field `/Ff` bit 1 (`ReadOnly = 1 << 0`) forced by post-signature locks.
- `strip_all_restrictions(&mut Document) -> StripReport`:
  1. If encrypted with empty user password (owner-password-only lock, which is 99% of locked PDFs), decrypts all strings/streams and deletes `/Encrypt`.
  2. Deletes `/Perms` from `/Root` catalog.
  3. Iterates all AcroForm fields & page widget annotations: removes `/Lock` dictionaries, clears `ReadOnly` bit on unsigned fields (optionally preserves signed signature fields' visual state while unlocking the rest of the document), removes `/FieldMDP` transform params if requested.
  4. Removes `/NeedAppearances` corruption and cleans trailer IDs.
  5. Returns a structured `StripReport` listing every restriction found and removed.

### 3.2 The "Nuke" Pipeline (`pdf-engine/src/nuke.rs`)
Exact user-specified semantics:
1. **Analyze & Snapshot AcroForm**:
   - Walk `/Root /AcroForm /Fields` recursively (handling parent/child inheritance of `/FT`, `/Ff`, `/V`, `/DV`, `/Opt`, `/DA`, `/Q`, `/T` full dotted names).
   - Map every widget annotation to its 0-based page index and `/Rect` `[x1, y1, x2, y2]` in PDF user space.
   - Classify each field:
     - **Already-Signed Signature** (`/FT /Sig` AND `/V` resolves to a dict with `/Contents` or `/ByteRange`): **KEEP** its visual appearance on the page during rasterization! Do NOT clear it, and do NOT re-add it as an interactive field (it is baked cleanly into the nuked page image, preserving the visual signature).
     - **Unsigned Signature Block** (`/FT /Sig` without signed `/V`): record its exact page, rect, field name, tooltip (`/TU`), and flags. Remove its widget before rasterization so no empty box artifact doubles up, then **re-add** it as a clean unsigned `/FT /Sig` field after nuking.
     - **All Other Form Fields** (`/Tx`, `/Btn` checkbox/radio, `/Ch` dropdown/listbox): record their exact page, rect, field name, type, current value (`/V`), export values (`/AP /N` keys for checkboxes/radios), options (`/Opt`), default appearance (`/DA`), alignment (`/Q`), flags (`/Ff` with `ReadOnly` cleared!), and tooltip (`/TU`). Remove/clear them before rasterization so values aren't double-baked into the background image!
2. **Clean Print-to-PDF (Hard Strip)**:
   - Render each page of the field-cleared document (with already-signed signatures preserved!) at configurable DPI (default 200 DPI, option for 150/300 DPI) using `hayro`.
   - Build a brand-new, pristine PDF from scratch using `pdf-writer`, preserving exact original page MediaBox dimensions (in points), embedding each rendered page as high-quality JPEG/Flate image XObject. Zero Adobe metadata, zero XFA, zero JS, zero `/Perms`, zero `/Encrypt`, zero corrupt object streams.
3. **Restore Form Fields & Unsigned Signature Blocks**:
   - Load the newly generated clean PDF in `lopdf`.
   - Reconstruct `/Root /AcroForm` with standard `/DR` Helvetica font resource and `/NeedAppearances true`.
   - Re-add every non-signed form field at its exact original page & `/Rect` with its previous `/V` value restored (plus generated `/AP /N` appearance stream so every viewer renders the restored value immediately!).
   - Re-add every unsigned signature block at its exact original page & `/Rect` as a clean, ready-to-sign `/FT /Sig` widget!
4. **Output**:
   - Write to `<same_dir>/<stem>_nuked.pdf` (auto-incrementing if file exists or configurable overwrite/path).
   - Return `NukeReport` (pages nuked, signed sigs baked, unsigned sigs restored, form fields restored with values, output path).

### 3.3 XFA-to-Standard-PDF Renderer (`pdf-engine/src/xfa.rs`)
Many government/DoD/enterprise PDFs are dynamic XFA forms showing only *"Please wait... If this message is not eventually replaced..."* in non-Adobe viewers.
1. **Detection**: Check `/Root /AcroForm /XFA` (either a single stream or array `[name1, stream1, name2, stream2, ...]`).
2. **XML Extraction & Parsing**: Decompress and assemble `template`, `datasets`, `form`, and `config` XML packets; parse with `roxmltree`.
3. **Data Binding**: Extract `<xfa:datasets><xfa:data>` values into a hierarchical lookup map matching XFA SOM expressions (`form1.Page1.Name`, relative names, indexed occurrences).
4. **Layout Engine**:
   - Parse `<pageArea>` / `<medium>` (letter/legal/A4, portrait/landscape, margins) and `<contentArea>`.
   - Recursively lay out `<subform>` containers supporting `layout="position"` (explicit `x`, `y`, `w`, `h` with `in`, `mm`, `cm`, `pt` unit conversion) and `layout="tb"` / `layout="lr-tb"` / `layout="table"` / `layout="row"` (flowed layout with automatic page breaks!).
   - Render `<draw>` elements (static `<text>`, `<line>`, `<rectangle>`, `<arc>`, embedded base64 `<image>`).
   - Render `<field>` elements: render their `<caption>` label + border, and emit real interactive AcroForm fields (`Tx`, `Btn`, `Ch`, `Sig`) with bound `<datasets>` values!
5. **Standard PDF Generation**: Emit a clean, multi-page standard PDF via `pdf-writer` + `lopdf` AcroForm attachment. Completely removes `/XFA`.

### 3.4 Portfolio Flattener (`pdf-engine/src/portfolio.rs`)
1. **Detection**: Check `/Root /Collection` OR `/Root /Names /EmbeddedFiles` OR `/Root /AF`.
2. **Extraction**: Extract every embedded file stream + filename + description + creation date.
3. **Recursive Flattening**:
   - If an embedded file is a PDF (starts with `%PDF-`), recursively flatten it if it is itself a portfolio, or if it's XFA optionally convert it, then append all its pages.
   - If an embedded file is an image (PNG/JPEG), create a properly sized PDF page embedding that image.
   - If an embedded file is plain text/XML/CSV, render it cleanly onto paginated PDF pages.
   - Optionally include or skip the cover sheet page (configurable, default: skip generic "For the best experience, open this PDF portfolio in Acrobat" cover sheet!).
4. **Bookmarks**: Build a clean `/Outlines` bookmark tree pointing to the first page of each flattened attachment.

### 3.5 CAC / Certificate Signing (`pdf-sign`)
1. **Certificate Sources**:
   - **PKCS#11 (CAC / PIV / Smartcard)**: Uses `cryptoki` to dynamically load PKCS#11 modules (auto-scans `/opt/homebrew/lib/opensc-pkcs11.so`, `/usr/local/lib/opensc-pkcs11.so`, `/Library/OpenSC/lib/opensc-pkcs11.so`, `/usr/lib/ssh-keychain.dylib`, or user-specified path). Enumerates slots, tokens, certificates (X.509), prompts for PIN, signs hash with `CKM_SHA256_RSA_PKCS` or `CKM_ECDSA`.
   - **macOS Keychain**: Discovers signing identities (including CACs exposed natively via macOS CryptoTokenKit!) via macOS Security framework / `security` CLI bridge.
   - **PKCS#12 / PFX**: Loads `.p12`/`.pfx` files with password via `p12-keystore`.
2. **CMS/PKCS#7 Builder**: Builds valid RFC 5652 `SignedData` (`adbe.pkcs7.detached`) with SHA-256 digest, signing certificate chain, authenticated attributes (`contentType`, `messageDigest`, `signingTime`), and RSA/ECDSA signature.
3. **PDF Embedding**:
   - Supports signing an existing unsigned `/FT /Sig` field OR creating a new visible/invisible signature field on any page at user-chosen coordinates.
   - Generates a crisp visible appearance stream (Signer Name, Organization, Date/Time, Reason, Location, subtle vector seal).
   - Writes an incremental update (or full save) with exact `/ByteRange [0 offset1 offset2 len2]` and hex-encoded `/Contents <...>`.
4. **Verification**: Parses existing signatures in any PDF, verifies `/ByteRange` digest against CMS `messageDigest`, extracts signer CN/issuer/validity dates, and reports `Valid` / `Modified` / `Untrusted` / `Unsigned`.

### 3.6 Background Non-Focus-Stealing Visual Verification (`pdf-ui/src/platform.rs`)
Critical requirement from the user:
> *"For visual verification of the UI, make sure your windows of the app you open do so in the background and dont steal focus from whatever I am actually doing on this computer or pop up over it."*

Implementation:
- CLI flags `--background` and `--screenshot <output.png>` (plus `--screenshot-delay-ms <ms>` and `--open <file.pdf>`).
- On macOS, when `--background` is passed:
  - Set `NSApplicationActivationPolicy::Accessory` (or `Prohibited` / avoid `activateIgnoringOtherApps:`).
  - Order window using `orderBack:` instead of `makeKeyAndOrderFront:` so it opens **behind** all user windows and **never steals focus** or pops up over the user's work.
  - When `--screenshot <path>` is passed, after the GPUI frame renders, capture the app window directly via `CGWindowListCreateImage` targeting ONLY our app's `CGWindowID` (which works even when the window is behind other windows!) and save to `<path>`, then exit cleanly!

---

## 4. Batch Execution Plan

| Batch | Task | Model | Scope |
|---|---|---|---|
| **1** | **1A** | Opus 5.5 Medium | `pdf-engine`: Core document model, `hayro` renderer, text/search, Security Stripper, Page ops (merge/split/rotate/delete/reorder/crop/watermark/Bates), Forms & Annotations |
| **1** | **1B** | Opus 5.5 Medium | `pdf-engine`: Nuke Pipeline, XFA-to-Standard-PDF Renderer, Portfolio Flattener |
| **1** | **1C** | Gemini 4 Neon Medium | `pdf-sign`: CAC/PKCS#11, PKCS#12, macOS Keychain, CMS/PKCS#7 builder & verifier, PDF incremental signature embedding |
| **1** | **1D** | Gemini 4 Neon Medium | `app` CLI (`cli.rs`) + `pdf-engine/src/fixtures.rs` programmatic fixture generator & end-to-end integration tests |
| **2** | **2A** | Opus 5.5 Medium | `pdf-ui`: App shell, Theme, Document/Tab state, Async high-DPI PDF canvas (continuous/single/facing, zoom/pan), macOS `--background` + `--screenshot` capture |
| **2** | **2B** | Opus 5.5 Medium | `pdf-ui`: Interactive overlays (form filling, annotations, redaction, text selection, search highlights, signature block drawing, undo/redo) |
| **2** | **2C** | Gemini 4 Neon Medium | `pdf-ui`: Left sidebar (Thumbnails, Outline, Attachments/Portfolio, Signatures & Locks) + Right Inspector (Properties, Metadata, Form Fields) |
| **2** | **2D** | Gemini 4 Neon Medium | `pdf-ui`: Compact Toolbar, Smart Contextual Banners, Fuzzy Command Palette (`Cmd+K`), Shortcuts Overlay (`?`), Power Modals (Nuke, Merge, Split, Sign, Watermark, Export), Toasts |
| **3** | **3A–3B** | Mixed (Opus + Neon) | Integration polish, extra power features (reading modes, recent files, drag-and-drop, split/compare), visual QA fixes |
