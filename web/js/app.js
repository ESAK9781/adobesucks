import init, {
  WasmPdfDoc,
  merge_pdfs,
  sample_pdf,
  engine_version,
} from '../pkg/pdf_wasm.js';

// ---------------------------------------------------------------------------
// Application State
// ---------------------------------------------------------------------------

const state = {
  wasmReady: false,
  wasmInitPromise: null,
  doc: null,
  snapshot: null,
  filename: 'document.pdf',
  currentPage: 0,
  scale: 1.0,
  thumbGen: 0,
  mergeQueue: [], // Array<{ name: string, bytes: Uint8Array }>
  activeLeftTab: 'pages',
  activeRightTab: 'health',
  tool: 'select', // 'select' | 'text' | 'edit-text'
  canvasCssW: 0,
  canvasCssH: 0,
};

// ---------------------------------------------------------------------------
// DOM References
// ---------------------------------------------------------------------------

const $ = (id) => document.getElementById(id);

const els = {
  fileOpenInput: $('file-open-input'),
  fileMergeInput: $('file-merge-input'),
  workspace: $('workspace'),

  // Toolbar
  btnToggleLeft: $('btn-toggle-left'),
  btnToggleRight: $('btn-toggle-right'),
  btnOpen: $('btn-open'),
  btnMerge: $('btn-merge'),
  selectSample: $('select-sample'),
  btnStrip: $('btn-strip'),
  btnNuke: $('btn-nuke'),
  btnXfa: $('btn-xfa'),
  btnPortfolio: $('btn-portfolio'),
  btnAutoDeadobe: $('btn-auto-deadobe'),
  btnLockToggle: $('btn-lock-toggle'),
  lockToggleLabel: $('lock-toggle-label'),
  btnUndo: $('btn-undo'),
  btnRedo: $('btn-redo'),
  btnToolEditText: $('btn-tool-edit-text'),
  btnToolText: $('btn-tool-text'),
  btnWatermark: $('btn-watermark'),
  btnBates: $('btn-bates'),
  btnSplit: $('btn-split'),
  btnSearchFocus: $('btn-search-focus'),
  btnZoomOut: $('btn-zoom-out'),
  btnZoomIn: $('btn-zoom-in'),
  btnZoomFit: $('btn-zoom-fit'),
  zoomLabel: $('zoom-label'),
  btnPrevPage: $('btn-prev-page'),
  btnNextPage: $('btn-next-page'),
  inputPageNum: $('input-page-num'),
  totalPagesLabel: $('total-pages-label'),
  btnDownload: $('btn-download'),
  dirtyDot: $('dirty-dot'),

  // Contextual Banner
  engineLoadingBar: $('engine-loading-bar'),
  engineLoadingText: $('engine-loading-text'),
  contextBanner: $('context-banner'),
  contextBannerBadges: $('context-banner-badges'),
  contextBannerActions: $('context-banner-actions'),

  // Left Sidebar
  tabCountPages: $('tab-count-pages'),
  tabCountFiles: $('tab-count-files'),
  btnInsertBlank: $('btn-insert-blank'),
  thumbList: $('thumb-list'),
  attachmentList: $('attachment-list'),
  searchInput: $('search-input'),
  searchCaseSensitive: $('search-case-sensitive'),
  btnRunSearch: $('btn-run-search'),
  searchSummary: $('search-summary'),
  searchResults: $('search-results'),

  // Center Viewport
  welcomeView: $('welcome-view'),
  welcomeDropzone: $('welcome-dropzone'),
  btnWelcomeOpen: $('btn-welcome-open'),
  btnWelcomeMerge: $('btn-welcome-merge'),
  engineVersionLabel: $('engine-version-label'),
  canvasStage: $('canvas-stage'),
  pdfCanvas: $('pdf-canvas'),
  canvasOverlay: $('canvas-overlay'),
  statusFilename: $('status-filename'),
  lockStatusPill: $('lock-status-pill'),
  statusMeta: $('status-meta'),

  // Right Sidebar
  tabCountForms: $('tab-count-forms'),
  rightPanelHealth: $('right-panel-health'),
  rightPanelForms: $('right-panel-forms'),
  rightPanelText: $('right-panel-text'),
  textPageHeading: $('text-page-heading'),
  btnCopyText: $('btn-copy-text'),
  extractedTextBox: $('extracted-text-box'),

  // Overlays & Modals
  dropOverlay: $('drop-overlay'),
  loadingOverlay: $('loading-overlay'),
  loadingMessage: $('loading-message'),
  toastContainer: $('toast-container'),

  // Nuke Modal
  modalNuke: $('modal-nuke'),
  nukeRestoreFields: $('nuke-restore-fields'),
  nukeRestoreSigs: $('nuke-restore-sigs'),
  btnConfirmNuke: $('btn-confirm-nuke'),

  // Merge Modal
  modalMerge: $('modal-merge'),
  btnMergeAddFiles: $('btn-merge-add-files'),
  mergeFileList: $('merge-file-list'),
  btnConfirmMerge: $('btn-confirm-merge'),

  // Watermark Modal
  modalWatermark: $('modal-watermark'),
  wmText: $('wm-text'),
  wmSize: $('wm-size'),
  wmRotation: $('wm-rotation'),
  wmOpacity: $('wm-opacity'),
  wmOpacityVal: $('wm-opacity-val'),
  btnConfirmWatermark: $('btn-confirm-watermark'),

  // Bates Modal
  modalBates: $('modal-bates'),
  batesPrefix: $('bates-prefix'),
  batesSuffix: $('bates-suffix'),
  batesStart: $('bates-start'),
  batesDigits: $('bates-digits'),
  batesPosition: $('bates-position'),
  btnConfirmBates: $('btn-confirm-bates'),

  // Split Modal
  modalSplit: $('modal-split'),
  splitStart: $('split-start'),
  splitEnd: $('split-end'),
  btnSplitOpen: $('btn-split-open'),
  btnSplitDownload: $('btn-split-download'),
};

// ---------------------------------------------------------------------------
// Helpers (Safe DOM, Formatting, Downloads, Loading, Toasts)
// ---------------------------------------------------------------------------

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

function clearNode(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
}

function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}

function stripPdfExt(name) {
  return String(name || 'document').replace(/\.pdf$/i, '');
}

function clamp(val, min, max) {
  return Math.max(min, Math.min(max, val));
}

function errMsg(err) {
  if (!err) return 'Unknown error';
  if (typeof err === 'string') return err;
  if (err instanceof Error) return err.message || String(err);
  return String(err);
}

function triggerDownload(bytes, filename, mime = 'application/pdf') {
  const blob = new Blob([bytes], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1500);
}

function showToast(message, tone = 'info', durationMs = 4200) {
  const toast = el('div', `toast toast-${tone}`);
  const body = el('span', '', message);
  const closeBtn = el('button', 'toast-close', '\u00d7');
  closeBtn.type = 'button';
  closeBtn.setAttribute('aria-label', 'Dismiss notification');

  const remove = () => {
    if (toast.parentNode) toast.parentNode.removeChild(toast);
  };
  closeBtn.addEventListener('click', remove);

  toast.appendChild(body);
  toast.appendChild(closeBtn);
  els.toastContainer.appendChild(toast);

  if (durationMs > 0) {
    setTimeout(remove, durationMs);
  }
}

function nextFrame() {
  return new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve, 16)));
}

async function withLoading(message, fn) {
  els.loadingMessage.textContent = message;
  els.loadingOverlay.classList.remove('hidden');
  await nextFrame();
  try {
    return await fn();
  } finally {
    els.loadingOverlay.classList.add('hidden');
  }
}

function openModal(modalEl) {
  modalEl.classList.remove('hidden');
  const focusable = modalEl.querySelector('input:not([type="hidden"]), select, button.btn-primary');
  if (focusable) focusable.focus();
}

function closeModal(modalEl) {
  modalEl.classList.add('hidden');
}

function closeAllModals() {
  document.querySelectorAll('.modal-backdrop').forEach((m) => m.classList.add('hidden'));
}

function anyModalOpen() {
  return Array.from(document.querySelectorAll('.modal-backdrop')).some(
    (m) => !m.classList.contains('hidden')
  );
}

// ---------------------------------------------------------------------------
// IndexedDB Handoff Reader
// ---------------------------------------------------------------------------

function readAndClearHandoff() {
  return new Promise((resolve) => {
    if (!('indexedDB' in window)) {
      resolve(null);
      return;
    }
    let req;
    try {
      req = indexedDB.open('adobesucks_handoff', 1);
    } catch {
      resolve(null);
      return;
    }

    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains('files')) {
        db.createObjectStore('files');
      }
    };

    req.onerror = () => resolve(null);

    req.onsuccess = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains('files')) {
        db.close();
        resolve(null);
        return;
      }
      const tx = db.transaction('files', 'readwrite');
      const store = tx.objectStore('files');
      const getReq = store.get('pending');
      getReq.onsuccess = () => {
        const record = getReq.result || null;
        if (record) {
          store.delete('pending');
        }
        tx.oncomplete = () => {
          db.close();
          resolve(record);
        };
        tx.onerror = () => {
          db.close();
          resolve(record);
        };
      };
      getReq.onerror = () => {
        db.close();
        resolve(null);
      };
    };
  });
}

// ---------------------------------------------------------------------------
// Document Lifecycle & Refresh
// ---------------------------------------------------------------------------

function freeCurrentDoc() {
  if (state.doc) {
    try {
      state.doc.free();
    } catch {
      // Ignore already-freed handle
    }
    state.doc = null;
  }
}

async function loadPdfBytes(bytes, filename, { fitOnLoad = true } = {}) {
  if (!state.wasmReady) {
    showToast('WASM engine is still initializing…', 'warn');
    return;
  }
  const u8 = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  let newDoc;
  try {
    newDoc = new WasmPdfDoc(u8);
  } catch (err) {
    showToast(`Failed to open PDF: ${errMsg(err)}`, 'danger', 6000);
    return;
  }

  freeCurrentDoc();
  state.doc = newDoc;
  state.filename = filename || 'document.pdf';
  state.currentPage = 0;
  state.tool = 'select';

  els.welcomeView.classList.add('hidden');
  els.canvasStage.classList.remove('hidden');

  refreshAll({ fitZoom: fitOnLoad, rebuildThumbs: true });
}

function isDocumentLocked() {
  const sec = state.snapshot?.security;
  if (!sec) return false;
  return Boolean(sec.has_doc_mdp_lock || sec.is_encrypted || sec.has_owner_restrictions);
}

function performUndo() {
  if (!state.doc || !state.doc.can_undo()) return;
  const label = state.doc.undo_label() || 'Edit';
  try {
    const restoredPage = state.doc.undo(state.currentPage);
    if (typeof restoredPage === 'number') {
      state.currentPage = clamp(restoredPage, 0, Math.max(0, state.doc.page_count() - 1));
    }
    refreshAll({ rebuildThumbs: true });
    showToast(`Undid: ${label}`, 'info', 2000);
  } catch (err) {
    showToast(`Undo failed: ${errMsg(err)}`, 'danger');
  }
}

function performRedo() {
  if (!state.doc || !state.doc.can_redo()) return;
  const label = state.doc.redo_label() || 'Edit';
  try {
    const restoredPage = state.doc.redo(state.currentPage);
    if (typeof restoredPage === 'number') {
      state.currentPage = clamp(restoredPage, 0, Math.max(0, state.doc.page_count() - 1));
    }
    refreshAll({ rebuildThumbs: true });
    showToast(`Redid: ${label}`, 'info', 2000);
  } catch (err) {
    showToast(`Redo failed: ${errMsg(err)}`, 'danger');
  }
}

async function runToggleLock() {
  if (!state.doc) return;
  if (isDocumentLocked()) {
    await runStripRestrictions();
    return;
  }
  try {
    const lockedCount = state.doc.lock_document();
    state.tool = 'select';
    refreshAll({ rebuildThumbs: false });
    showToast(
      `Locked PDF (${lockedCount} form field${lockedCount === 1 ? '' : 's'} set read-only).`,
      'warn',
      3500
    );
  } catch (err) {
    showToast(`Lock failed: ${errMsg(err)}`, 'danger');
  }
}

function hasSecurityRestrictions(sec) {
  if (!sec) return false;
  return Boolean(
    sec.is_encrypted ||
      sec.has_owner_restrictions ||
      sec.has_doc_mdp_lock ||
      sec.has_usage_rights_drm ||
      sec.has_field_mdp_locks ||
      (sec.locked_signature_fields && sec.locked_signature_fields.length > 0) ||
      (sec.readonly_form_fields && sec.readonly_form_fields > 0)
  );
}

function refreshSnapshot() {
  if (!state.doc) {
    state.snapshot = null;
    return null;
  }
  try {
    const raw = state.doc.inspect_json();
    state.snapshot = JSON.parse(raw);
    const total = state.snapshot.page_count || 0;
    if (total > 0 && state.currentPage >= total) {
      state.currentPage = total - 1;
    }
    return state.snapshot;
  } catch (err) {
    showToast(`Inspection error: ${errMsg(err)}`, 'danger');
    return null;
  }
}

function refreshAll({ fitZoom = false, rebuildThumbs = true } = {}) {
  const snap = refreshSnapshot();
  updateToolbarState();
  renderContextBanner();
  renderHealthInspector();
  renderFormsInspector();
  renderAttachmentsPanel();
  clearSearchResults();

  if (snap && snap.page_count > 0) {
    if (fitZoom) {
      computeFitScale();
    }
    renderCurrentPage();
    renderTextInspector();
    if (rebuildThumbs) {
      renderThumbnails();
    } else {
      updateActiveThumbnailHighlight();
    }
  }
}

function updateToolbarState() {
  const hasDoc = Boolean(state.doc && state.snapshot);
  const snap = state.snapshot;
  const total = hasDoc ? snap.page_count : 0;

  els.btnStrip.disabled = !hasDoc;
  els.btnNuke.disabled = !hasDoc;
  els.btnXfa.disabled = !hasDoc || !snap.xfa?.is_xfa;
  els.btnPortfolio.disabled =
    !hasDoc || !(snap.portfolio?.is_portfolio && snap.portfolio?.embedded_files?.length > 0);
  els.btnAutoDeadobe.disabled = !hasDoc;

  const locked = hasDoc && isDocumentLocked();
  if (els.btnLockToggle) {
    els.btnLockToggle.disabled = !hasDoc;
    els.btnLockToggle.classList.toggle('btn-warn-soft', locked);
    els.btnLockToggle.classList.toggle('btn-ghost', !locked);
    if (els.lockToggleLabel) {
      els.lockToggleLabel.textContent = locked ? '🔒 Locked' : 'Lock PDF';
    }
    els.btnLockToggle.title = locked
      ? 'PDF is locked (read-only). Click to unlock.'
      : 'Lock this PDF (sets read-only permissions & DocMDP lock)';
  }
  if (els.lockStatusPill) {
    els.lockStatusPill.classList.toggle('hidden', !hasDoc);
    if (hasDoc) {
      els.lockStatusPill.classList.toggle('is-locked', locked);
      els.lockStatusPill.classList.toggle('is-unlocked', !locked);
      els.lockStatusPill.textContent = locked ? '🔒 Locked' : 'Unlocked';
    }
  }

  if (els.btnUndo) {
    const canUndo = hasDoc && state.doc.can_undo();
    els.btnUndo.disabled = !canUndo;
    els.btnUndo.title = canUndo
      ? `Undo ${state.doc.undo_label() || 'Edit'} (Ctrl/Cmd+Z)`
      : 'Undo (Ctrl/Cmd+Z)';
  }
  if (els.btnRedo) {
    const canRedo = hasDoc && state.doc.can_redo();
    els.btnRedo.disabled = !canRedo;
    els.btnRedo.title = canRedo
      ? `Redo ${state.doc.redo_label() || 'Edit'} (Ctrl/Cmd+Shift+Z)`
      : 'Redo (Ctrl/Cmd+Shift+Z)';
  }

  if (els.btnToolEditText) {
    els.btnToolEditText.disabled = !hasDoc || locked;
    els.btnToolEditText.classList.toggle('btn-tool-active', hasDoc && !locked && state.tool === 'edit-text');
    els.btnToolEditText.setAttribute('aria-pressed', String(hasDoc && !locked && state.tool === 'edit-text'));
  }
  if (els.btnToolText) {
    els.btnToolText.disabled = !hasDoc || locked;
    els.btnToolText.classList.toggle('btn-tool-active', hasDoc && !locked && state.tool === 'text');
    els.btnToolText.setAttribute('aria-pressed', String(hasDoc && !locked && state.tool === 'text'));
  }
  if (els.canvasOverlay) {
    els.canvasOverlay.classList.toggle('text-tool-active', hasDoc && !locked && state.tool === 'text');
  }
  els.btnWatermark.disabled = !hasDoc || locked;
  els.btnBates.disabled = !hasDoc || locked;
  els.btnSplit.disabled = !hasDoc;
  els.btnSearchFocus.disabled = !hasDoc;
  els.btnInsertBlank.disabled = !hasDoc || locked;
  els.btnCopyText.disabled = !hasDoc;

  els.btnZoomOut.disabled = !hasDoc;
  els.btnZoomIn.disabled = !hasDoc;
  els.btnZoomFit.disabled = !hasDoc;

  els.btnPrevPage.disabled = !hasDoc || state.currentPage <= 0;
  els.btnNextPage.disabled = !hasDoc || state.currentPage >= total - 1;
  els.inputPageNum.disabled = !hasDoc;
  els.inputPageNum.max = String(Math.max(1, total));
  els.inputPageNum.value = hasDoc ? String(state.currentPage + 1) : '0';
  els.totalPagesLabel.textContent = String(total);

  els.btnDownload.disabled = !hasDoc;
  els.dirtyDot.classList.toggle('hidden', !(hasDoc && state.doc.is_dirty()));

  els.searchInput.disabled = !hasDoc;
  els.btnRunSearch.disabled = !hasDoc;

  els.zoomLabel.textContent = `${Math.round(state.scale * 100)}%`;

  els.tabCountPages.textContent = String(total);
  els.tabCountFiles.textContent = String(snap?.portfolio?.embedded_files?.length || 0);
  els.tabCountForms.textContent = String(snap?.form_fields?.length || 0);

  if (hasDoc) {
    els.statusFilename.textContent = state.filename;
    const meta = snap.metadata || {};
    const pageInfo = snap.pages?.[state.currentPage];
    const dims = pageInfo
      ? `${Math.round(pageInfo.width_pt)}\u00d7${Math.round(pageInfo.height_pt)} pt`
      : '';
    els.statusMeta.textContent = [
      `PDF ${meta.pdf_version || '?'}`,
      `${total} ${total === 1 ? 'page' : 'pages'}`,
      dims,
      formatBytes(meta.file_size_bytes || 0),
    ]
      .filter(Boolean)
      .join(' \u00b7 ');
  } else {
    els.statusFilename.textContent = 'No document loaded';
    els.statusMeta.textContent = '';
  }
}

// ---------------------------------------------------------------------------
// Smart Contextual Banner
// ---------------------------------------------------------------------------

function renderContextBanner() {
  clearNode(els.contextBannerBadges);
  clearNode(els.contextBannerActions);

  const snap = state.snapshot;
  if (!snap) {
    els.contextBanner.classList.add('hidden');
    return;
  }

  const hasPort = Boolean(
    snap.portfolio?.is_portfolio && snap.portfolio?.embedded_files?.length > 0
  );
  const hasXfa = Boolean(snap.xfa?.is_xfa);
  const hasSec = hasSecurityRestrictions(snap.security);

  const issues = [];
  if (hasPort) {
    issues.push('portfolio');
    els.contextBannerBadges.appendChild(
      el('span', 'badge badge-warn', `Portfolio (${snap.portfolio.embedded_files.length} files)`)
    );
    const btn = el('button', 'btn btn-sm btn-warn-soft', 'Flatten Portfolio');
    btn.type = 'button';
    btn.addEventListener('click', runFlattenPortfolio);
    els.contextBannerActions.appendChild(btn);
  }

  if (hasXfa) {
    issues.push('xfa');
    els.contextBannerBadges.appendChild(
      el(
        'span',
        'badge badge-warn',
        snap.xfa.is_dynamic_xfa ? 'Dynamic XFA' : 'XFA Form'
      )
    );
    const btn = el('button', 'btn btn-sm btn-warn-soft', 'Convert XFA to Standard PDF');
    btn.type = 'button';
    btn.addEventListener('click', runConvertXfa);
    els.contextBannerActions.appendChild(btn);
  }

  if (hasSec) {
    issues.push('security');
    els.contextBannerBadges.appendChild(el('span', 'badge badge-danger', 'Security Locks'));
    const btn = el('button', 'btn btn-sm btn-danger-soft', 'Strip All Restrictions');
    btn.type = 'button';
    btn.addEventListener('click', runStripRestrictions);
    els.contextBannerActions.appendChild(btn);
  }

  if (issues.length === 0) {
    els.contextBanner.classList.add('hidden');
    return;
  }

  if (issues.length > 1) {
    const allBtn = el('button', 'btn btn-sm btn-primary', 'De-Adobe Everything');
    allBtn.type = 'button';
    allBtn.addEventListener('click', runAutoDeAdobe);
    els.contextBannerActions.appendChild(allBtn);
  }

  els.contextBanner.classList.remove('hidden');
}

// ---------------------------------------------------------------------------
// Canvas Rendering & Zoom
// ---------------------------------------------------------------------------

function computeFitScale() {
  const snap = state.snapshot;
  if (!snap || !snap.pages || !snap.pages[state.currentPage]) {
    state.scale = 1.0;
    return;
  }
  const page = snap.pages[state.currentPage];
  const rotated = Math.abs(page.rotation || 0) % 180 === 90;
  const dispW = rotated ? page.height_pt : page.width_pt;
  const dispH = rotated ? page.width_pt : page.height_pt;

  const availW = Math.max(240, els.canvasStage.clientWidth - 48);
  const availH = Math.max(240, els.canvasStage.clientHeight - 48);

  const fitW = availW / Math.max(1, dispW);
  const fitH = availH / Math.max(1, dispH);
  state.scale = clamp(Math.min(fitW, fitH), 0.35, 2.5);
}

function renderCurrentPage({ rebuildOverlay = true } = {}) {
  if (!state.doc || !state.snapshot || state.snapshot.page_count === 0) return;
  state.doc.set_current_page(state.currentPage);

  const dpr = Math.min(window.devicePixelRatio || 1, 3);
  const renderScale = clamp(state.scale * dpr, 0.25, 6.0);

  let cssW = 0;
  let cssH = 0;
  let buf;
  try {
    buf = state.doc.render_page(state.currentPage, renderScale);
    const w = buf.width;
    const h = buf.height;
    const rgba = buf.rgba();

    cssW = Math.round((w / renderScale) * state.scale);
    cssH = Math.round((h / renderScale) * state.scale);

    const canvas = els.pdfCanvas;
    canvas.width = w;
    canvas.height = h;
    canvas.style.width = `${cssW}px`;
    canvas.style.height = `${cssH}px`;
    state.canvasCssW = cssW;
    state.canvasCssH = cssH;

    const ctx = canvas.getContext('2d');
    const clamped = new Uint8ClampedArray(rgba.buffer, rgba.byteOffset, rgba.byteLength);
    ctx.putImageData(new ImageData(clamped, w, h), 0, 0);
  } catch (err) {
    showToast(`Render failed: ${errMsg(err)}`, 'danger');
  } finally {
    if (buf) buf.free();
  }

  if (rebuildOverlay && cssW > 0 && cssH > 0) {
    renderCanvasOverlay(cssW, cssH);
  }

  updateToolbarState();
  updateActiveThumbnailHighlight();
}

// ---------------------------------------------------------------------------
// Interactive Canvas Overlay (Direct Form Filling & Inline Text Editing)
// ---------------------------------------------------------------------------

function setTool(nextTool) {
  if (isDocumentLocked() && nextTool !== 'select') {
    showToast('PDF is locked. Click Unlock / Strip Locks first to edit.', 'warn', 2800);
    return;
  }
  state.tool = nextTool === 'text' || nextTool === 'edit-text' ? nextTool : 'select';
  updateToolbarState();
  if (state.canvasCssW > 0 && state.canvasCssH > 0) {
    renderCanvasOverlay(state.canvasCssW, state.canvasCssH);
  }
  if (state.tool === 'text') {
    showToast('Click anywhere on the PDF to add text (Esc to cancel).', 'info', 2800);
  } else if (state.tool === 'edit-text') {
    showToast('Click any highlighted text line on the PDF to edit or erase it (Esc to cancel).', 'info', 3000);
  }
}

function pageDisplaySize(page) {
  const rot = ((page.rotation || 0) % 360 + 360) % 360;
  return rot === 90 || rot === 270
    ? [page.height_pt, page.width_pt]
    : [page.width_pt, page.height_pt];
}

function pdfToDisplay(page, x, y) {
  const w = page.width_pt;
  const h = page.height_pt;
  const ox = page.origin_x || 0;
  const oy = page.origin_y || 0;
  const u = x - ox;
  const v = h - (y - oy);
  const rot = ((page.rotation || 0) % 360 + 360) % 360;
  if (rot === 90) return [h - v, u];
  if (rot === 180) return [w - u, h - v];
  if (rot === 270) return [v, w - u];
  return [u, v];
}

function displayToPdf(page, dx, dy) {
  const w = page.width_pt;
  const h = page.height_pt;
  const ox = page.origin_x || 0;
  const oy = page.origin_y || 0;
  const rot = ((page.rotation || 0) % 360 + 360) % 360;
  let u;
  let v;
  if (rot === 90) {
    u = dy;
    v = h - dx;
  } else if (rot === 180) {
    u = w - dx;
    v = h - dy;
  } else if (rot === 270) {
    u = w - dy;
    v = dx;
  } else {
    u = dx;
    v = dy;
  }
  return [u + ox, h - v + oy];
}

function pdfRectToCss(page, rect, cssW, cssH) {
  const [dispW, dispH] = pageDisplaySize(page);
  if (!dispW || !dispH) return { left: 0, top: 0, width: 0, height: 0 };
  const [ax, ay] = pdfToDisplay(page, rect.x1, rect.y1);
  const [bx, by] = pdfToDisplay(page, rect.x2, rect.y2);
  const sx = cssW / dispW;
  const sy = cssH / dispH;
  return {
    left: Math.min(ax, bx) * sx,
    top: Math.min(ay, by) * sy,
    width: Math.abs(ax - bx) * sx,
    height: Math.abs(ay - by) * sy,
  };
}

function renderCanvasOverlay(cssW, cssH) {
  const overlay = els.canvasOverlay;
  if (!overlay) return;
  clearNode(overlay);

  const snap = state.snapshot;
  const page = snap?.pages?.[state.currentPage];
  if (!snap || !page) return;

  overlay.style.width = `${cssW}px`;
  overlay.style.height = `${cssH}px`;

  // 0. When Edit Text mode is active, render clickable boxes over existing non-form PDF text lines
  if (state.tool === 'edit-text' && !isDocumentLocked() && state.doc) {
    let lines = [];
    try {
      lines = JSON.parse(state.doc.page_text_lines_json(state.currentPage));
    } catch {
      lines = [];
    }
    for (const line of lines) {
      const box = pdfRectToCss(page, line.rect, cssW, cssH);
      if (box.width < 6 || box.height < 5) continue;
      const hit = el('div', 'overlay-text-line');
      hit.style.left = `${Math.max(0, box.left - 2)}px`;
      hit.style.top = `${Math.max(0, box.top - 2)}px`;
      hit.style.width = `${box.width + 4}px`;
      hit.style.height = `${Math.max(box.height + 4, 16)}px`;
      hit.title = `Click to edit: "${line.text}"`;
      hit.addEventListener('click', (e) => {
        e.stopPropagation();
        startInlineTextLineEdit(line, box);
      });
      overlay.appendChild(hit);
    }
    return;
  }

  // 1. Editable FreeText & TextNote annotations on this page
  const annots = (snap.annotations || []).filter(
    (a) => a.page_index === state.currentPage && (a.kind === 'FreeText' || a.kind === 'TextNote')
  );
  for (const annot of annots) {
    const box = pdfRectToCss(page, annot.rect, cssW, cssH);
    if (box.width < 4 || box.height < 4) continue;

    const wrap = el('div', 'overlay-annot');
    wrap.style.left = `${box.left}px`;
    wrap.style.top = `${box.top}px`;
    wrap.style.width = `${Math.max(box.width, 40)}px`;
    wrap.style.height = `${Math.max(box.height, 22)}px`;
    wrap.title = 'Click to edit text directly on the PDF';

    const ta = document.createElement('textarea');
    ta.className = 'overlay-annot-textarea';
    ta.value = annot.contents || '';
    ta.disabled = isDocumentLocked();
    ta.style.fontSize = `${clamp(Math.round(12 * state.scale), 10, 28)}px`;
    ta.setAttribute('aria-label', 'Edit PDF text annotation');

    let timer = null;
    const commitAnnot = (rebuildAfter = false) => {
      if (!state.doc) return;
      try {
        state.doc.set_annotation_contents(state.currentPage, annot.id, ta.value);
        refreshSnapshot();
        updateToolbarState();
        renderCurrentPage({ rebuildOverlay: rebuildAfter });
        renderSingleThumbnail(state.currentPage);
      } catch (err) {
        showToast(`Could not update text: ${errMsg(err)}`, 'danger');
      }
    };

    ta.addEventListener('input', () => {
      clearTimeout(timer);
      timer = setTimeout(() => commitAnnot(false), 200);
    });
    ta.addEventListener('blur', () => {
      clearTimeout(timer);
      if (ta.value !== (annot.contents || '')) {
        commitAnnot(true);
      }
    });
    ta.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Escape') {
        ta.blur();
      }
    });

    if (!isDocumentLocked()) {
      const delBtn = el('button', 'overlay-annot-delete', '\u00d7');
      delBtn.type = 'button';
      delBtn.title = 'Delete text';
      delBtn.setAttribute('aria-label', 'Delete text annotation');
      delBtn.addEventListener('mousedown', (e) => e.preventDefault());
      delBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!state.doc) return;
        try {
          state.doc.remove_annotation(state.currentPage, annot.id);
          refreshAll({ rebuildThumbs: false });
          renderSingleThumbnail(state.currentPage);
          showToast('Removed text annotation.', 'ok', 2000);
        } catch (err) {
          showToast(`Could not remove text: ${errMsg(err)}`, 'danger');
        }
      });
      wrap.append(ta, delBtn);
    } else {
      wrap.append(ta);
    }
    overlay.appendChild(wrap);
  }

  // 2. Interactive AcroForm fields directly on this page
  const fields = (snap.form_fields || []).filter((f) => f.page_index === state.currentPage);
  for (const field of fields) {
    const kind = normalizeFieldKind(field.kind);
    const box = pdfRectToCss(page, field.rect, cssW, cssH);
    if (box.width < 3 || box.height < 3) continue;

    const readonlyTip = field.is_readonly
      ? `${field.name} (Read-only — click Strip Locks to unlock)`
      : field.tooltip || field.name;

    if (kind === 'Text') {
      const wrap = el('div', 'overlay-field');
      wrap.style.left = `${box.left}px`;
      wrap.style.top = `${box.top}px`;
      wrap.style.width = `${box.width}px`;
      wrap.style.height = `${box.height}px`;

      const input = field.is_multiline
        ? document.createElement('textarea')
        : document.createElement('input');
      if (!field.is_multiline) input.type = 'text';
      input.className = 'overlay-text-input';
      input.value = field.value ?? '';
      input.disabled = Boolean(field.is_readonly || isDocumentLocked());
      input.title = readonlyTip;
      input.setAttribute('aria-label', field.name);
      if (field.alignment === 1) input.style.textAlign = 'center';
      else if (field.alignment === 2) input.style.textAlign = 'right';
      const fontSize = field.is_multiline
        ? clamp(Math.round(11 * state.scale), 9, 22)
        : clamp(Math.round(Math.min(box.height * 0.68, 13 * state.scale)), 9, 22);
      input.style.fontSize = `${fontSize}px`;

      let timer = null;
      let lastCommitted = input.value;
      const commitField = (rebuildOverlayAfter = false) => {
        if (!state.doc) return;
        if (input.value === lastCommitted && !rebuildOverlayAfter) return;
        try {
          state.doc.set_field_value(field.name, input.value);
          lastCommitted = input.value;
          refreshSnapshot();
          updateToolbarState();
          renderCurrentPage({ rebuildOverlay: rebuildOverlayAfter });
          renderSingleThumbnail(state.currentPage);
          renderFormsInspector();
        } catch (err) {
          showToast(`Could not update ${field.name}: ${errMsg(err)}`, 'danger');
        }
      };

      input.addEventListener('input', () => {
        clearTimeout(timer);
        timer = setTimeout(() => commitField(false), 220);
      });
      input.addEventListener('blur', (e) => {
        clearTimeout(timer);
        const movingInsideOverlay =
          e.relatedTarget && els.canvasOverlay && els.canvasOverlay.contains(e.relatedTarget);
        if (input.value !== lastCommitted) {
          commitField(!movingInsideOverlay);
        }
      });
      input.addEventListener('keydown', (e) => {
        e.stopPropagation();
        if (e.key === 'Escape') {
          input.blur();
        } else if (e.key === 'Enter' && !field.is_multiline) {
          e.preventDefault();
          clearTimeout(timer);
          commitField(true);
          input.blur();
        }
      });

      wrap.appendChild(input);
      overlay.appendChild(wrap);
    } else if (kind === 'Dropdown' || kind === 'ListBox') {
      const wrap = el('div', 'overlay-field');
      wrap.style.left = `${box.left}px`;
      wrap.style.top = `${box.top}px`;
      wrap.style.width = `${box.width}px`;
      wrap.style.height = `${box.height}px`;

      const sel = document.createElement('select');
      sel.className = 'overlay-select';
      sel.disabled = Boolean(field.is_readonly || isDocumentLocked());
      sel.title = readonlyTip;
      sel.setAttribute('aria-label', field.name);
      sel.style.fontSize = `${clamp(Math.round(Math.min(box.height * 0.68, 13 * state.scale)), 9, 22)}px`;

      const opts = Array.isArray(field.options) ? [...field.options] : [];
      const cur = field.value ?? '';
      if (cur && !opts.includes(cur)) opts.unshift(cur);
      if (opts.length === 0) opts.push('');
      for (const optVal of opts) {
        const opt = document.createElement('option');
        opt.value = optVal;
        opt.textContent = optVal || '(empty)';
        if (optVal === cur) opt.selected = true;
        sel.appendChild(opt);
      }

      sel.addEventListener('change', () => {
        if (!state.doc) return;
        try {
          state.doc.set_field_value(field.name, sel.value);
          refreshAfterFieldEdit({ pageIndex: state.currentPage });
        } catch (err) {
          showToast(`Could not update ${field.name}: ${errMsg(err)}`, 'danger');
        }
      });

      wrap.appendChild(sel);
      overlay.appendChild(wrap);
    } else if (kind === 'Checkbox') {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'overlay-field overlay-check-hit';
      btn.style.left = `${box.left}px`;
      btn.style.top = `${box.top}px`;
      btn.style.width = `${Math.max(box.width, 14)}px`;
      btn.style.height = `${Math.max(box.height, 14)}px`;
      btn.disabled = Boolean(field.is_readonly || isDocumentLocked());
      btn.title = readonlyTip;
      btn.setAttribute('role', 'checkbox');
      btn.setAttribute('aria-checked', String(Boolean(field.is_checked)));
      btn.setAttribute('aria-label', field.name);

      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!state.doc) return;
        try {
          state.doc.set_checkbox(field.name, !field.is_checked);
          refreshAfterFieldEdit({ pageIndex: state.currentPage });
        } catch (err) {
          showToast(`Could not toggle ${field.name}: ${errMsg(err)}`, 'danger');
        }
      });
      overlay.appendChild(btn);
    } else if (kind === 'Radio') {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'overlay-field overlay-check-hit';
      btn.style.left = `${box.left}px`;
      btn.style.top = `${box.top}px`;
      btn.style.width = `${Math.max(box.width, 14)}px`;
      btn.style.height = `${Math.max(box.height, 14)}px`;
      btn.disabled = Boolean(field.is_readonly || isDocumentLocked());
      btn.title = readonlyTip;
      btn.setAttribute('role', 'radio');
      btn.setAttribute('aria-checked', String(Boolean(field.is_checked)));
      btn.setAttribute('aria-label', `${field.name}: ${field.export_value || 'option'}`);

      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!state.doc) return;
        try {
          state.doc.set_radio(field.name, field.export_value || null);
          refreshAfterFieldEdit({ pageIndex: state.currentPage });
        } catch (err) {
          showToast(`Could not select ${field.name}: ${errMsg(err)}`, 'danger');
        }
      });
      overlay.appendChild(btn);
    } else if (kind === 'Signature') {
      const sig = el('div', `overlay-field overlay-sig${field.is_signed ? ' is-signed' : ''}`);
      sig.style.left = `${box.left}px`;
      sig.style.top = `${box.top}px`;
      sig.style.width = `${box.width}px`;
      sig.style.height = `${box.height}px`;
      sig.title = field.is_signed
        ? `${field.name} — Signed (preserved by Nuke)`
        : `${field.name} — Unsigned signature block`;
      overlay.appendChild(sig);
    }
  }
}

function startNewCanvasTextAt(clientX, clientY) {
  if (!state.doc || !state.snapshot) return;
  const page = state.snapshot.pages?.[state.currentPage];
  const overlay = els.canvasOverlay;
  if (!page || !overlay || !state.canvasCssW || !state.canvasCssH) return;

  const rect = overlay.getBoundingClientRect();
  const clickX = clamp(clientX - rect.left, 0, Math.max(0, state.canvasCssW - 120));
  const clickY = clamp(clientY - rect.top, 0, Math.max(0, state.canvasCssH - 32));
  const boxW = Math.min(200 * state.scale, state.canvasCssW - clickX);
  const boxH = Math.min(44 * state.scale, state.canvasCssH - clickY);

  const wrap = el('div', 'overlay-annot is-new');
  wrap.style.left = `${clickX}px`;
  wrap.style.top = `${clickY}px`;
  wrap.style.width = `${Math.max(120, boxW)}px`;
  wrap.style.height = `${Math.max(32, boxH)}px`;

  const ta = document.createElement('textarea');
  ta.className = 'overlay-annot-textarea';
  ta.placeholder = 'Type text…';
  ta.style.fontSize = `${clamp(Math.round(12 * state.scale), 10, 28)}px`;

  let finalized = false;
  const finish = (save) => {
    if (finalized) return;
    finalized = true;
    const text = ta.value.trim();
    wrap.remove();
    setTool('select');
    if (!save || !text || !state.doc) return;

    const [dispW, dispH] = pageDisplaySize(page);
    const sx = dispW / state.canvasCssW;
    const sy = dispH / state.canvasCssH;
    const [x1, y1] = displayToPdf(page, clickX * sx, clickY * sy);
    const [x2, y2] = displayToPdf(
      page,
      (clickX + Math.max(120, boxW)) * sx,
      (clickY + Math.max(32, boxH)) * sy
    );

    const annot = {
      id: `ft-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      page_index: state.currentPage,
      kind: 'FreeText',
      rect: {
        x1: Math.min(x1, x2),
        y1: Math.min(y1, y2),
        x2: Math.max(x1, x2),
        y2: Math.max(y1, y2),
      },
      contents: text,
      author: 'adobesucks',
      color: [0.07, 0.09, 0.15],
      opacity: 1.0,
      ink_paths: [],
    };
    try {
      state.doc.add_annotation_json(JSON.stringify(annot));
      refreshAll({ rebuildThumbs: false });
      renderSingleThumbnail(state.currentPage);
      showToast('Added text to PDF.', 'ok', 2200);
    } catch (err) {
      showToast(`Could not add text: ${errMsg(err)}`, 'danger');
    }
  };

  ta.addEventListener('blur', () => finish(true));
  ta.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      finish(false);
    } else if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      finish(true);
    }
  });

  wrap.appendChild(ta);
  overlay.appendChild(wrap);
  ta.focus();
}

function startInlineTextLineEdit(line, box) {
  const overlay = els.canvasOverlay;
  if (!overlay || !state.doc) return;

  const input = document.createElement('input');
  input.type = 'text';
  input.className = 'overlay-text-line-input';
  input.value = line.text || '';
  input.style.left = `${Math.max(0, box.left - 3)}px`;
  input.style.top = `${Math.max(0, box.top - 3)}px`;
  input.style.width = `${Math.max(box.width + 24, 120)}px`;
  input.style.height = `${Math.max(box.height + 6, 22)}px`;
  input.style.fontSize = `${clamp(Math.round((line.font_size || 12) * state.scale), 10, 32)}px`;
  input.setAttribute('aria-label', 'Edit PDF text line');

  let finalized = false;
  const finish = (save) => {
    if (finalized) return;
    finalized = true;
    const nextText = input.value;
    input.remove();
    if (!save || nextText === line.text || !state.doc) return;
    try {
      state.doc.replace_text_region(
        state.currentPage,
        line.rect.x1,
        line.rect.y1,
        line.rect.x2,
        line.rect.y2,
        nextText,
        line.font_size || 12
      );
      refreshAll({ rebuildThumbs: false });
      renderSingleThumbnail(state.currentPage);
      showToast(
        nextText
          ? 'Updated PDF text.'
          : 'Covered text visually (run Nuke PDF to permanently rasterize).',
        'ok',
        2600
      );
    } catch (err) {
      showToast(`Could not edit text: ${errMsg(err)}`, 'danger');
    }
  };

  input.addEventListener('blur', () => finish(true));
  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      finish(false);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      finish(true);
    }
  });

  overlay.appendChild(input);
  input.focus();
  input.select();
}

function goToPage(index) {
  if (!state.snapshot) return;
  const total = state.snapshot.page_count;
  if (total === 0) return;
  const next = clamp(index, 0, total - 1);
  if (next === state.currentPage) return;
  state.currentPage = next;
  renderCurrentPage();
  renderTextInspector();
}

function setZoom(newScale) {
  if (!state.doc) return;
  state.scale = clamp(newScale, 0.25, 4.0);
  renderCurrentPage();
}

// ---------------------------------------------------------------------------
// Left Sidebar: Thumbnails, Attachments, Search
// ---------------------------------------------------------------------------

function updateActiveThumbnailHighlight() {
  const cards = els.thumbList.querySelectorAll('.thumb-card');
  cards.forEach((card) => {
    const idx = Number(card.dataset.pageIndex);
    card.classList.toggle('active', idx === state.currentPage);
  });
}

function renderThumbnails() {
  const gen = ++state.thumbGen;
  clearNode(els.thumbList);

  const snap = state.snapshot;
  if (!state.doc || !snap || snap.page_count === 0) {
    els.thumbList.appendChild(el('div', 'empty-note', 'Open a PDF to view and organize pages.'));
    return;
  }

  const total = snap.page_count;
  const canvases = [];

  for (let i = 0; i < total; i++) {
    const card = el('div', 'thumb-card' + (i === state.currentPage ? ' active' : ''));
    card.dataset.pageIndex = String(i);
    card.addEventListener('click', () => goToPage(i));

    const wrap = el('div', 'thumb-canvas-wrap');
    const cvs = document.createElement('canvas');
    wrap.appendChild(cvs);
    canvases.push(cvs);

    const footer = el('div', 'thumb-footer');
    footer.appendChild(el('span', 'thumb-page-num', `Page ${i + 1}`));

    const actions = el('div', 'thumb-actions');

    const btnRot = el('button', 'thumb-btn', '\u21bb');
    btnRot.type = 'button';
    btnRot.title = 'Rotate 90\u00b0 CW';
    btnRot.addEventListener('click', (e) => {
      e.stopPropagation();
      rotatePageAt(i, 90);
    });

    const btnUp = el('button', 'thumb-btn', '\u2191');
    btnUp.type = 'button';
    btnUp.title = 'Move page up';
    btnUp.disabled = i === 0;
    btnUp.addEventListener('click', (e) => {
      e.stopPropagation();
      movePage(i, i - 1);
    });

    const btnDown = el('button', 'thumb-btn', '\u2193');
    btnDown.type = 'button';
    btnDown.title = 'Move page down';
    btnDown.disabled = i === total - 1;
    btnDown.addEventListener('click', (e) => {
      e.stopPropagation();
      movePage(i, i + 1);
    });

    const btnDel = el('button', 'thumb-btn danger', '\u00d7');
    btnDel.type = 'button';
    btnDel.title = 'Delete page';
    btnDel.disabled = total <= 1;
    btnDel.addEventListener('click', (e) => {
      e.stopPropagation();
      deletePageAt(i);
    });

    actions.append(btnRot, btnUp, btnDown, btnDel);
    footer.appendChild(actions);

    card.append(wrap, footer);
    els.thumbList.appendChild(card);
  }

  // Render thumbnail bitmaps incrementally so large PDFs stay responsive.
  let idx = 0;
  function renderBatch() {
    if (gen !== state.thumbGen || !state.doc) return;
    const batchEnd = Math.min(idx + 3, total);
    for (; idx < batchEnd; idx++) {
      let buf;
      try {
        buf = state.doc.render_thumbnail(idx, 180);
        const cvs = canvases[idx];
        cvs.width = buf.width;
        cvs.height = buf.height;
        const rgba = buf.rgba();
        const clamped = new Uint8ClampedArray(rgba.buffer, rgba.byteOffset, rgba.byteLength);
        cvs.getContext('2d').putImageData(new ImageData(clamped, buf.width, buf.height), 0, 0);
      } catch {
        // Leave blank placeholder if a thumbnail fails
      } finally {
        if (buf) buf.free();
      }
    }
    if (idx < total) {
      requestAnimationFrame(renderBatch);
    }
  }
  requestAnimationFrame(renderBatch);
}

function renderSingleThumbnail(pageIndex) {
  if (!state.doc) return;
  const card = els.thumbList.querySelector(`.thumb-card[data-page-index="${pageIndex}"]`);
  const cvs = card?.querySelector('canvas');
  if (!cvs) return;
  let buf;
  try {
    buf = state.doc.render_thumbnail(pageIndex, 180);
    cvs.width = buf.width;
    cvs.height = buf.height;
    const rgba = buf.rgba();
    const clamped = new Uint8ClampedArray(rgba.buffer, rgba.byteOffset, rgba.byteLength);
    cvs.getContext('2d').putImageData(new ImageData(clamped, buf.width, buf.height), 0, 0);
  } catch {
    // Ignore thumbnail update error
  } finally {
    if (buf) buf.free();
  }
}

function renderAttachmentsPanel() {
  clearNode(els.attachmentList);
  const files = state.snapshot?.portfolio?.embedded_files || [];

  if (files.length === 0) {
    els.attachmentList.appendChild(el('div', 'empty-note', 'No embedded attachments found.'));
    return;
  }

  for (const file of files) {
    const card = el('div', 'attachment-card');
    card.appendChild(el('div', 'attachment-name', file.name));

    const meta = el('div', 'attachment-meta');
    meta.appendChild(el('span', '', formatBytes(file.size_bytes)));
    if (file.is_pdf) {
      meta.appendChild(el('span', 'badge badge-neutral', 'PDF'));
    }
    card.appendChild(meta);

    const dlBtn = el('button', 'btn btn-sm', 'Download Attachment');
    dlBtn.type = 'button';
    dlBtn.addEventListener('click', () => {
      if (!state.doc) return;
      try {
        const bytes = state.doc.extract_embedded_file(file.name);
        triggerDownload(
          bytes,
          file.name,
          file.is_pdf ? 'application/pdf' : 'application/octet-stream'
        );
        showToast(`Downloaded ${file.name}`, 'ok');
      } catch (err) {
        showToast(`Failed to extract attachment: ${errMsg(err)}`, 'danger');
      }
    });
    card.appendChild(dlBtn);
    els.attachmentList.appendChild(card);
  }
}

function clearSearchResults() {
  els.searchSummary.textContent = '';
  clearNode(els.searchResults);
  els.searchResults.appendChild(
    el('div', 'empty-note', 'Enter text to search across all pages.')
  );
}

function runSearch() {
  if (!state.doc) return;
  const query = els.searchInput.value.trim();
  if (!query) {
    clearSearchResults();
    return;
  }

  const caseSensitive = els.searchCaseSensitive.checked;
  let hits = [];
  try {
    hits = JSON.parse(state.doc.search_text_json(query, caseSensitive));
  } catch (err) {
    showToast(`Search failed: ${errMsg(err)}`, 'danger');
    return;
  }

  clearNode(els.searchResults);
  els.searchSummary.textContent = `${hits.length} ${hits.length === 1 ? 'match' : 'matches'}`;

  if (hits.length === 0) {
    els.searchResults.appendChild(el('div', 'empty-note', `No matches for "${query}".`));
    return;
  }

  for (const hit of hits) {
    const btn = el('button', 'search-hit');
    btn.type = 'button';
    btn.appendChild(el('span', 'search-hit-page', `Page ${(hit.page_index ?? 0) + 1}`));
    btn.appendChild(el('span', 'search-hit-snippet', hit.snippet || '(match)'));
    btn.addEventListener('click', () => goToPage(hit.page_index ?? 0));
    els.searchResults.appendChild(btn);
  }
}

// ---------------------------------------------------------------------------
// Right Inspector: Health, Forms, Text
// ---------------------------------------------------------------------------

function makeKvRow(key, value) {
  const row = el('div', 'kv-row');
  row.appendChild(el('span', 'kv-key', key));
  row.appendChild(el('span', 'kv-val', value));
  return row;
}

function makeFlagRow(label, flagged, badText = 'Detected', okText = 'None') {
  const row = el('div', 'flag-row');
  row.appendChild(el('span', '', label));
  row.appendChild(
    el('span', `badge ${flagged ? 'badge-danger' : 'badge-ok'}`, flagged ? badText : okText)
  );
  return row;
}

function renderHealthInspector() {
  clearNode(els.rightPanelHealth);
  const snap = state.snapshot;
  if (!snap) {
    els.rightPanelHealth.appendChild(
      el(
        'div',
        'empty-note',
        'Load a PDF to inspect security, XFA, portfolio, and metadata diagnostics.'
      )
    );
    return;
  }

  const sec = snap.security || {};
  const xfa = snap.xfa || {};
  const port = snap.portfolio || {};
  const meta = snap.metadata || {};

  // Security Card
  const secCard = el('div', 'inspector-card');
  const secHead = el('div', 'inspector-card-head');
  secHead.appendChild(el('span', 'inspector-card-title', 'Security & Locks'));
  const secFlagged = hasSecurityRestrictions(sec);
  secHead.appendChild(
    el('span', `badge ${secFlagged ? 'badge-danger' : 'badge-ok'}`, secFlagged ? 'Restricted' : 'Clean')
  );
  secCard.appendChild(secHead);

  const flags = el('div', 'flag-list');
  flags.append(
    makeFlagRow('Encryption', Boolean(sec.is_encrypted), 'Encrypted', 'No'),
    makeFlagRow('Owner Restrictions', Boolean(sec.has_owner_restrictions), 'Locked', 'No'),
    makeFlagRow('DocMDP Lock', Boolean(sec.has_doc_mdp_lock), 'Locked', 'No'),
    makeFlagRow('Usage Rights DRM', Boolean(sec.has_usage_rights_drm), 'Present', 'No'),
    makeFlagRow('FieldMDP Locks', Boolean(sec.has_field_mdp_locks), 'Present', 'No'),
    makeFlagRow(
      'Locked Signatures',
      (sec.locked_signature_fields?.length || 0) > 0,
      String(sec.locked_signature_fields?.length || 0),
      '0'
    ),
    makeFlagRow(
      'Read-Only Fields',
      (sec.readonly_form_fields || 0) > 0,
      String(sec.readonly_form_fields || 0),
      '0'
    )
  );
  secCard.appendChild(flags);
  els.rightPanelHealth.appendChild(secCard);

  // XFA Card
  const xfaCard = el('div', 'inspector-card');
  const xfaHead = el('div', 'inspector-card-head');
  xfaHead.appendChild(el('span', 'inspector-card-title', 'Adobe XFA'));
  xfaHead.appendChild(
    el(
      'span',
      `badge ${xfa.is_xfa ? 'badge-warn' : 'badge-ok'}`,
      xfa.is_xfa ? (xfa.is_dynamic_xfa ? 'Dynamic XFA' : 'Static XFA') : 'Standard PDF'
    )
  );
  xfaCard.appendChild(xfaHead);
  if (xfa.is_xfa) {
    const kv = el('div', 'kv-list');
    kv.appendChild(makeKvRow('XFA Fields', String(xfa.field_count || 0)));
    if (xfa.packet_names?.length) {
      kv.appendChild(makeKvRow('Packets', xfa.packet_names.join(', ')));
    }
    xfaCard.appendChild(kv);
  }
  els.rightPanelHealth.appendChild(xfaCard);

  // Portfolio Card
  const portCard = el('div', 'inspector-card');
  const portHead = el('div', 'inspector-card-head');
  portHead.appendChild(el('span', 'inspector-card-title', 'PDF Portfolio'));
  portHead.appendChild(
    el(
      'span',
      `badge ${port.is_portfolio ? 'badge-warn' : 'badge-neutral'}`,
      port.is_portfolio ? `${port.embedded_files?.length || 0} Files` : 'No'
    )
  );
  portCard.appendChild(portHead);
  if (port.is_portfolio || (port.embedded_files?.length || 0) > 0) {
    const kv = el('div', 'kv-list');
    kv.appendChild(makeKvRow('Collection Dict', port.has_collection_dict ? 'Yes' : 'No'));
    kv.appendChild(makeKvRow('Embedded Files', String(port.embedded_files?.length || 0)));
    portCard.appendChild(kv);
  }
  els.rightPanelHealth.appendChild(portCard);

  // Document Metadata Card
  const metaCard = el('div', 'inspector-card');
  const metaHead = el('div', 'inspector-card-head');
  metaHead.appendChild(el('span', 'inspector-card-title', 'Document Info'));
  metaCard.appendChild(metaHead);

  const metaKv = el('div', 'kv-list');
  metaKv.append(
    makeKvRow('PDF Version', meta.pdf_version || 'Unknown'),
    makeKvRow('Pages', String(snap.page_count ?? 0)),
    makeKvRow('File Size', formatBytes(meta.file_size_bytes || 0))
  );
  if (meta.title) metaKv.appendChild(makeKvRow('Title', meta.title));
  if (meta.author) metaKv.appendChild(makeKvRow('Author', meta.author));
  if (meta.subject) metaKv.appendChild(makeKvRow('Subject', meta.subject));
  if (meta.creator) metaKv.appendChild(makeKvRow('Creator', meta.creator));
  if (meta.producer) metaKv.appendChild(makeKvRow('Producer', meta.producer));
  metaCard.appendChild(metaKv);
  els.rightPanelHealth.appendChild(metaCard);
}

function normalizeFieldKind(kind) {
  if (typeof kind === 'string') return kind;
  if (kind && typeof kind === 'object' && 'Unknown' in kind) return String(kind.Unknown);
  return 'Unknown';
}

function renderFormsInspector() {
  clearNode(els.rightPanelForms);
  const fields = state.snapshot?.form_fields || [];

  if (fields.length === 0) {
    els.rightPanelForms.appendChild(
      el('div', 'empty-note', 'No form fields detected in this document.')
    );
    return;
  }

  // Group radio widgets that share a field name so they render as one radio group.
  const renderedRadioGroups = new Set();

  for (const field of fields) {
    const kind = normalizeFieldKind(field.kind);

    if (kind === 'Radio') {
      if (renderedRadioGroups.has(field.name)) continue;
      renderedRadioGroups.add(field.name);

      const groupWidgets = fields.filter(
        (f) => normalizeFieldKind(f.kind) === 'Radio' && f.name === field.name
      );
      els.rightPanelForms.appendChild(buildRadioFieldCard(field, groupWidgets));
      continue;
    }

    const card = el('div', 'form-field-card');
    const head = el('div', 'form-field-head');
    head.appendChild(el('span', 'form-field-name', field.name));

    const tags = el('div', 'form-field-tags');
    const pageBtn = el('button', 'page-pill-btn', `p.${(field.page_index ?? 0) + 1}`);
    pageBtn.type = 'button';
    pageBtn.title = 'Jump to page';
    pageBtn.addEventListener('click', () => goToPage(field.page_index ?? 0));
    tags.appendChild(pageBtn);

    if (field.is_readonly) {
      tags.appendChild(el('span', 'badge badge-warn', 'Read-only'));
    }
    if (kind === 'Signature') {
      tags.appendChild(
        el(
          'span',
          `badge ${field.is_signed ? 'badge-ok' : 'badge-neutral'}`,
          field.is_signed ? 'Signed' : 'Unsigned'
        )
      );
    }
    head.appendChild(tags);
    card.appendChild(head);

    if (field.tooltip) {
      card.appendChild(el('div', 'form-field-tooltip', field.tooltip));
    }

    if (kind === 'Checkbox') {
      const lbl = el('label', 'checkbox-row');
      const cb = document.createElement('input');
      cb.type = 'checkbox';
      cb.checked = Boolean(field.is_checked);
      cb.disabled = Boolean(field.is_readonly);
      cb.addEventListener('change', () => {
        if (!state.doc) return;
        try {
          state.doc.set_checkbox(field.name, cb.checked);
          refreshAfterFieldEdit();
        } catch (err) {
          showToast(`Could not update checkbox: ${errMsg(err)}`, 'danger');
        }
      });
      lbl.append(cb, el('span', '', cb.checked ? 'Checked' : 'Unchecked'));
      card.appendChild(lbl);
    } else if (kind === 'Dropdown' || kind === 'ListBox') {
      const select = document.createElement('select');
      select.className = 'select-input';
      select.disabled = Boolean(field.is_readonly);

      const opts = field.options && field.options.length > 0 ? field.options : [''];
      if (field.value && !opts.includes(field.value)) {
        const currentOpt = document.createElement('option');
        currentOpt.value = field.value;
        currentOpt.textContent = field.value;
        select.appendChild(currentOpt);
      }
      for (const optVal of opts) {
        const opt = document.createElement('option');
        opt.value = optVal;
        opt.textContent = optVal || '(empty)';
        select.appendChild(opt);
      }
      select.value = field.value ?? '';

      select.addEventListener('change', () => {
        if (!state.doc) return;
        try {
          state.doc.set_field_value(field.name, select.value);
          refreshAfterFieldEdit();
        } catch (err) {
          showToast(`Could not update field: ${errMsg(err)}`, 'danger');
        }
      });
      card.appendChild(select);
    } else if (kind === 'Text') {
      const input = field.is_multiline
        ? document.createElement('textarea')
        : document.createElement('input');
      input.className = field.is_multiline ? 'textarea-input' : 'text-input';
      if (!field.is_multiline) input.type = 'text';
      else input.rows = 3;
      input.value = field.value ?? '';
      input.disabled = Boolean(field.is_readonly);
      input.placeholder = 'Enter value…';

      let debounceTimer = null;
      const commit = () => {
        if (!state.doc) return;
        try {
          state.doc.set_field_value(field.name, input.value);
          refreshAfterFieldEdit({ rebuildForms: false, pageIndex: field.page_index });
        } catch (err) {
          showToast(`Could not update field: ${errMsg(err)}`, 'danger');
        }
      };

      input.addEventListener('input', () => {
        clearTimeout(debounceTimer);
        debounceTimer = setTimeout(commit, 180);
      });
      input.addEventListener('change', () => {
        clearTimeout(debounceTimer);
        commit();
      });
      card.appendChild(input);
    } else if (kind === 'Signature') {
      card.appendChild(
        el(
          'div',
          'form-field-tooltip',
          field.is_signed
            ? 'Digital signature present (preserved by Nuke).'
            : 'Unsigned signature field.'
        )
      );
    } else {
      card.appendChild(el('div', 'form-field-tooltip', `Field type: ${kind}`));
    }

    els.rightPanelForms.appendChild(card);
  }
}

function buildRadioFieldCard(primaryField, widgets) {
  const card = el('div', 'form-field-card');
  const head = el('div', 'form-field-head');
  head.appendChild(el('span', 'form-field-name', primaryField.name));

  const tags = el('div', 'form-field-tags');
  const pageBtn = el('button', 'page-pill-btn', `p.${(primaryField.page_index ?? 0) + 1}`);
  pageBtn.type = 'button';
  pageBtn.addEventListener('click', () => goToPage(primaryField.page_index ?? 0));
  tags.appendChild(pageBtn);
  if (primaryField.is_readonly) {
    tags.appendChild(el('span', 'badge badge-warn', 'Read-only'));
  }
  head.appendChild(tags);
  card.appendChild(head);

  const group = el('div', 'radio-group');
  const options = [];
  const checkedByVal = new Map();
  for (const w of widgets) {
    if (w.export_value) {
      if (!options.includes(w.export_value)) {
        options.push(w.export_value);
      }
      if (w.is_checked) {
        checkedByVal.set(w.export_value, true);
      }
    }
  }
  if (options.length === 0) options.push('Yes');

  const currentVal = primaryField.value ?? '';
  const hasExplicitWidgetCheck = checkedByVal.size > 0;
  const radioName = `radio-${primaryField.name}`;

  for (const optVal of options) {
    const lbl = el('label', 'checkbox-row');
    const rb = document.createElement('input');
    rb.type = 'radio';
    rb.name = radioName;
    rb.value = optVal;
    rb.checked = hasExplicitWidgetCheck ? Boolean(checkedByVal.get(optVal)) : currentVal === optVal;
    rb.disabled = Boolean(primaryField.is_readonly);
    rb.addEventListener('change', () => {
      if (!state.doc || !rb.checked) return;
      try {
        state.doc.set_radio(primaryField.name, optVal);
        refreshAfterFieldEdit({ pageIndex: primaryField.page_index });
      } catch (err) {
        showToast(`Could not update radio group: ${errMsg(err)}`, 'danger');
      }
    });
    lbl.append(rb, el('span', '', optVal));
    group.appendChild(lbl);
  }

  // Clear selection option
  if (!primaryField.is_readonly) {
    const clearBtn = el('button', 'btn btn-ghost btn-sm', 'Clear selection');
    clearBtn.type = 'button';
    clearBtn.addEventListener('click', () => {
      if (!state.doc) return;
      try {
        state.doc.set_radio(primaryField.name, null);
        refreshAfterFieldEdit();
      } catch (err) {
        showToast(`Could not clear radio group: ${errMsg(err)}`, 'danger');
      }
    });
    group.appendChild(clearBtn);
  }

  card.appendChild(group);
  return card;
}

function refreshAfterFieldEdit({ rebuildForms = true, pageIndex = null } = {}) {
  refreshSnapshot();
  updateToolbarState();
  renderCurrentPage();
  if (typeof pageIndex === 'number') {
    renderSingleThumbnail(pageIndex);
  } else {
    renderSingleThumbnail(state.currentPage);
  }
  if (rebuildForms) {
    renderFormsInspector();
  }
}

function renderTextInspector() {
  if (!state.doc || !state.snapshot) {
    els.textPageHeading.textContent = 'Page Text';
    els.extractedTextBox.textContent = 'No document loaded.';
    return;
  }
  els.textPageHeading.textContent = `Page ${state.currentPage + 1} Text`;
  try {
    const txt = state.doc.extract_page_text(state.currentPage);
    els.extractedTextBox.textContent = txt && txt.trim().length > 0
      ? txt
      : '(No extractable text on this page)';
  } catch (err) {
    els.extractedTextBox.textContent = `Text extraction error: ${errMsg(err)}`;
  }
}

// ---------------------------------------------------------------------------
// De-Adobe Operations
// ---------------------------------------------------------------------------

async function runStripRestrictions() {
  if (!state.doc) return;
  await withLoading('Stripping Adobe restrictions…', async () => {
    try {
      const report = JSON.parse(state.doc.strip_restrictions_json());
      refreshAll({ rebuildThumbs: true });
      showToast(
        `Stripped restrictions (locks=${report.removed_lock_dicts ?? 0}, unlocked fields=${report.unlocked_readonly_fields ?? 0}).`,
        'ok'
      );
    } catch (err) {
      showToast(`Strip restrictions failed: ${errMsg(err)}`, 'danger', 6000);
    }
  });
}

async function runNukePipeline() {
  if (!state.doc) return;
  const dpiRadio = document.querySelector('input[name="nuke-dpi"]:checked');
  const dpi = Number(dpiRadio?.value || 200);
  const restoreFields = els.nukeRestoreFields.checked;
  const restoreSigs = els.nukeRestoreSigs.checked;

  closeModal(els.modalNuke);

  await withLoading(`Nuking PDF at ${dpi} DPI…`, async () => {
    try {
      const report = JSON.parse(
        state.doc.nuke_pdf_json(dpi, restoreFields, restoreSigs)
      );
      refreshAll({ fitZoom: true, rebuildThumbs: true });
      showToast(
        `Nuked ${report.pages_nuked ?? 0} pages (${report.form_fields_restored ?? 0} fields restored, ${report.signed_signatures_preserved ?? 0} signed sigs preserved).`,
        'ok',
        5500
      );
    } catch (err) {
      showToast(`Nuke pipeline failed: ${errMsg(err)}`, 'danger', 6500);
    }
  });
}

async function runConvertXfa() {
  if (!state.doc) return;
  await withLoading('Converting XFA to standard PDF…', async () => {
    try {
      const report = JSON.parse(state.doc.convert_xfa_json());
      state.currentPage = 0;
      refreshAll({ fitZoom: true, rebuildThumbs: true });
      showToast(
        `Converted XFA (${report.pages_generated ?? 0} pages, ${report.form_fields_created ?? 0} form fields).`,
        'ok'
      );
    } catch (err) {
      showToast(`XFA conversion failed: ${errMsg(err)}`, 'danger', 6000);
    }
  });
}

async function runFlattenPortfolio() {
  if (!state.doc) return;
  await withLoading('Flattening PDF Portfolio…', async () => {
    try {
      const report = JSON.parse(state.doc.flatten_portfolio_json(true));
      state.currentPage = 0;
      refreshAll({ fitZoom: true, rebuildThumbs: true });
      showToast(
        `Flattened ${report.files_flattened ?? 0} files into ${report.total_pages ?? 0} pages.`,
        'ok'
      );
    } catch (err) {
      showToast(`Portfolio flatten failed: ${errMsg(err)}`, 'danger', 6000);
    }
  });
}

async function runAutoDeAdobe() {
  if (!state.doc) return;
  await withLoading('Running Auto De-Adobe…', async () => {
    try {
      const actions = JSON.parse(state.doc.de_adobe_all_json(false, 200));
      state.currentPage = 0;
      refreshAll({ fitZoom: true, rebuildThumbs: true });
      if (actions.length === 0) {
        showToast('Document is already clean — no Adobe restrictions found.', 'info');
      } else {
        showToast(actions.join(' \u2022 '), 'ok', 6000);
      }
    } catch (err) {
      state.currentPage = 0;
      refreshAll({ fitZoom: true, rebuildThumbs: true });
      showToast(`Auto De-Adobe failed: ${errMsg(err)}`, 'danger', 6000);
    }
  });
}

// ---------------------------------------------------------------------------
// Page Operations & Tools
// ---------------------------------------------------------------------------

function rotatePageAt(pageIndex, deltaDeg) {
  if (!state.doc) return;
  try {
    state.doc.rotate_page(pageIndex, deltaDeg);
    refreshAll({ rebuildThumbs: true });
    showToast(`Rotated page ${pageIndex + 1} by ${deltaDeg}\u00b0.`, 'ok', 2500);
  } catch (err) {
    showToast(`Rotate failed: ${errMsg(err)}`, 'danger');
  }
}

function deletePageAt(pageIndex) {
  if (!state.doc) return;
  try {
    state.doc.delete_page(pageIndex);
    if (pageIndex < state.currentPage) {
      state.currentPage = Math.max(0, state.currentPage - 1);
    } else if (state.currentPage >= state.doc.page_count()) {
      state.currentPage = Math.max(0, state.doc.page_count() - 1);
    }
    refreshAll({ rebuildThumbs: true });
    showToast(`Deleted page ${pageIndex + 1}.`, 'ok', 2500);
  } catch (err) {
    showToast(`Delete page failed: ${errMsg(err)}`, 'danger');
  }
}

function movePage(fromIndex, toIndex) {
  if (!state.doc) return;
  try {
    state.doc.move_page(fromIndex, toIndex);
    if (state.currentPage === fromIndex) {
      state.currentPage = toIndex;
    } else if (state.currentPage === toIndex) {
      state.currentPage = fromIndex;
    }
    refreshAll({ rebuildThumbs: true });
  } catch (err) {
    showToast(`Reorder failed: ${errMsg(err)}`, 'danger');
  }
}

function insertBlankPage() {
  if (!state.doc) return;
  const insertAt = Math.min(state.currentPage + 1, state.doc.page_count());
  try {
    state.doc.insert_blank_page(insertAt, 612, 792);
    state.currentPage = insertAt;
    refreshAll({ rebuildThumbs: true });
    showToast(`Inserted blank page at page ${insertAt + 1}.`, 'ok', 2500);
  } catch (err) {
    showToast(`Insert page failed: ${errMsg(err)}`, 'danger');
  }
}

function applyWatermark() {
  if (!state.doc) return;
  const text = els.wmText.value.trim();
  if (!text) {
    showToast('Enter watermark text first.', 'warn');
    return;
  }
  const size = clamp(Number(els.wmSize.value) || 48, 8, 200);
  const opacity = clamp(Number(els.wmOpacity.value) || 0.25, 0.05, 1.0);
  const rawRotation = Number(els.wmRotation.value);
  const rotation = Number.isFinite(rawRotation) && els.wmRotation.value.trim() !== '' ? rawRotation : 45;

  closeModal(els.modalWatermark);
  try {
    state.doc.add_watermark(text, size, opacity, rotation);
    refreshAll({ rebuildThumbs: true });
    showToast(`Applied watermark "${text}".`, 'ok');
  } catch (err) {
    showToast(`Watermark failed: ${errMsg(err)}`, 'danger');
  }
}

function applyBates() {
  if (!state.doc) return;
  const prefix = els.batesPrefix.value;
  const suffix = els.batesSuffix.value;
  const rawStart = Number(els.batesStart.value);
  const startNum = Math.max(
    0,
    Math.floor(Number.isFinite(rawStart) && els.batesStart.value.trim() !== '' ? rawStart : 1)
  );
  const digits = clamp(Math.floor(Number(els.batesDigits.value) || 6), 1, 12);
  const position = els.batesPosition.value || 'bottom-right';

  closeModal(els.modalBates);
  try {
    // start_number is u64 in Rust -> BigInt in wasm-bindgen
    state.doc.add_bates_numbers(prefix, suffix, BigInt(startNum), digits, position);
    refreshAll({ rebuildThumbs: true });
    showToast('Applied Bates numbering to all pages.', 'ok');
  } catch (err) {
    showToast(`Bates numbering failed: ${errMsg(err)}`, 'danger');
  }
}

function extractRange(openInStudio) {
  if (!state.doc || !state.snapshot) return;
  const total = state.snapshot.page_count;
  const start = clamp(Math.floor(Number(els.splitStart.value) || 1), 1, total);
  const end = clamp(Math.floor(Number(els.splitEnd.value) || total), start, total);

  closeModal(els.modalSplit);
  try {
    const bytes = state.doc.extract_page_range(start, end);
    const outName = `${stripPdfExt(state.filename)}_p${start}-${end}.pdf`;
    if (openInStudio) {
      loadPdfBytes(bytes, outName, { fitOnLoad: true });
      showToast(`Opened extracted pages ${start}\u2013${end}.`, 'ok');
    } else {
      triggerDownload(bytes, outName);
      showToast(`Downloaded pages ${start}\u2013${end} as ${outName}.`, 'ok');
    }
  } catch (err) {
    showToast(`Extract failed: ${errMsg(err)}`, 'danger');
  }
}

function downloadCurrentPdf() {
  if (!state.doc) return;
  try {
    const bytes = state.doc.export_bytes();
    const stem = stripPdfExt(state.filename);
    const outName = state.doc.is_dirty() ? `${stem}_edited.pdf` : `${stem}.pdf`;
    triggerDownload(bytes, outName);
    showToast(`Downloaded ${outName} (${formatBytes(bytes.length)}).`, 'ok');
  } catch (err) {
    showToast(`Export failed: ${errMsg(err)}`, 'danger');
  }
}

// ---------------------------------------------------------------------------
// Merge Modal
// ---------------------------------------------------------------------------

function renderMergeQueue() {
  clearNode(els.mergeFileList);
  els.btnConfirmMerge.disabled = state.mergeQueue.length < 2;

  if (state.mergeQueue.length === 0) {
    els.mergeFileList.appendChild(
      el('div', 'empty-note', 'Add two or more PDF files to combine them into one document.')
    );
    return;
  }

  state.mergeQueue.forEach((item, idx) => {
    const row = el('div', 'merge-item');
    row.appendChild(
      el('span', 'merge-item-name', `${idx + 1}. ${item.name} (${formatBytes(item.bytes.length)})`)
    );

    const actions = el('div', 'merge-item-actions');
    const up = el('button', 'thumb-btn', '\u2191');
    up.type = 'button';
    up.disabled = idx === 0;
    up.addEventListener('click', () => {
      [state.mergeQueue[idx - 1], state.mergeQueue[idx]] = [
        state.mergeQueue[idx],
        state.mergeQueue[idx - 1],
      ];
      renderMergeQueue();
    });

    const down = el('button', 'thumb-btn', '\u2193');
    down.type = 'button';
    down.disabled = idx === state.mergeQueue.length - 1;
    down.addEventListener('click', () => {
      [state.mergeQueue[idx + 1], state.mergeQueue[idx]] = [
        state.mergeQueue[idx],
        state.mergeQueue[idx + 1],
      ];
      renderMergeQueue();
    });

    const rm = el('button', 'thumb-btn danger', '\u00d7');
    rm.type = 'button';
    rm.addEventListener('click', () => {
      state.mergeQueue.splice(idx, 1);
      renderMergeQueue();
    });

    actions.append(up, down, rm);
    row.appendChild(actions);
    els.mergeFileList.appendChild(row);
  });
}

async function addFilesToMergeQueue(fileList) {
  for (const file of Array.from(fileList || [])) {
    const buf = await file.arrayBuffer();
    state.mergeQueue.push({ name: file.name, bytes: new Uint8Array(buf) });
  }
  renderMergeQueue();
}

async function confirmMerge() {
  if (state.mergeQueue.length < 2) return;
  const buffers = state.mergeQueue.map((item) => item.bytes);
  const count = buffers.length;
  closeModal(els.modalMerge);

  await withLoading(`Merging ${count} PDFs…`, async () => {
    try {
      const merged = merge_pdfs(buffers);
      state.mergeQueue = [];
      renderMergeQueue();
      await loadPdfBytes(merged, 'merged.pdf', { fitOnLoad: true });
      showToast(`Merged ${count} PDFs (${state.snapshot?.page_count ?? 0} pages).`, 'ok');
    } catch (err) {
      showToast(`Merge failed: ${errMsg(err)}`, 'danger', 6000);
    }
  });
}

// ---------------------------------------------------------------------------
// Sample Loader & Local File Open
// ---------------------------------------------------------------------------

const SAMPLE_FILENAMES = {
  locked: 'sample_locked.pdf',
  xfa: 'sample_xfa.pdf',
  portfolio: 'sample_portfolio.pdf',
  form: 'sample_form.pdf',
  simple: 'sample_demo.pdf',
};

async function ensureWasmReady() {
  if (state.wasmReady) return true;
  if (state.wasmInitPromise) {
    await state.wasmInitPromise;
  }
  return state.wasmReady;
}

function setEngineControlsDisabled(disabled) {
  els.btnOpen.disabled = disabled;
  els.btnMerge.disabled = disabled;
  els.selectSample.disabled = disabled;
  els.btnWelcomeOpen.disabled = disabled;
  els.btnWelcomeMerge.disabled = disabled;
  document.querySelectorAll('[data-sample-kind]').forEach((card) => {
    card.disabled = disabled;
  });
}

async function loadSample(kind) {
  if (!kind) return;
  await withLoading(`Generating ${kind} sample PDF…`, async () => {
    try {
      if (!(await ensureWasmReady())) {
        showToast('WebAssembly PDF engine is not available.', 'danger');
        return;
      }
      const bytes = sample_pdf(kind);
      const name = Object.hasOwn(SAMPLE_FILENAMES, kind)
        ? SAMPLE_FILENAMES[kind]
        : `sample_${kind}.pdf`;
      await loadPdfBytes(bytes, name, { fitOnLoad: true });
      showToast(`Loaded sample: ${name}`, 'info', 3000);
    } catch (err) {
      showToast(`Failed to generate sample: ${errMsg(err)}`, 'danger');
    }
  });
}

async function openLocalFile(file) {
  if (!file) return;
  await withLoading(`Opening ${file.name}…`, async () => {
    if (!(await ensureWasmReady())) {
      showToast('WebAssembly PDF engine is not available.', 'danger');
      return;
    }
    const buf = await file.arrayBuffer();
    await loadPdfBytes(new Uint8Array(buf), file.name, { fitOnLoad: true });
    showToast(`Opened ${file.name}`, 'ok', 2800);
  });
}

// ---------------------------------------------------------------------------
// Tabs & Sidebar Controls
// ---------------------------------------------------------------------------

function setLeftTab(tabName) {
  state.activeLeftTab = tabName;
  document.querySelectorAll('[data-left-tab]').forEach((btn) => {
    const active = btn.dataset.leftTab === tabName;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', String(active));
  });
  $('left-panel-pages').classList.toggle('hidden', tabName !== 'pages');
  $('left-panel-attachments').classList.toggle('hidden', tabName !== 'attachments');
  $('left-panel-search').classList.toggle('hidden', tabName !== 'search');
}

function setRightTab(tabName) {
  state.activeRightTab = tabName;
  document.querySelectorAll('[data-right-tab]').forEach((btn) => {
    const active = btn.dataset.rightTab === tabName;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', String(active));
  });
  els.rightPanelHealth.classList.toggle('hidden', tabName !== 'health');
  els.rightPanelForms.classList.toggle('hidden', tabName !== 'forms');
  els.rightPanelText.classList.toggle('hidden', tabName !== 'text');
}

function toggleLeftSidebar() {
  if (window.innerWidth <= 860) {
    els.workspace.classList.toggle('mobile-show-left');
    els.workspace.classList.remove('mobile-show-right');
  } else {
    els.workspace.classList.toggle('left-collapsed');
  }
}

function toggleRightSidebar() {
  if (window.innerWidth <= 860) {
    els.workspace.classList.toggle('mobile-show-right');
    els.workspace.classList.remove('mobile-show-left');
  } else {
    els.workspace.classList.toggle('right-collapsed');
  }
}

// ---------------------------------------------------------------------------
// Event Wiring
// ---------------------------------------------------------------------------

function closeAllDropdowns() {
  document.querySelectorAll('[data-dropdown].is-open').forEach((dd) => {
    dd.classList.remove('is-open');
    dd.querySelector('.toolbar-dropdown-trigger')?.setAttribute('aria-expanded', 'false');
    dd.querySelector('.toolbar-menu')?.classList.add('hidden');
  });
}

function bindEvents() {
  // Organized Toolbar Dropdown Menus
  document.querySelectorAll('[data-dropdown]').forEach((dd) => {
    const trigger = dd.querySelector('.toolbar-dropdown-trigger');
    const menu = dd.querySelector('.toolbar-menu');
    if (!trigger || !menu) return;

    trigger.addEventListener('click', (e) => {
      e.stopPropagation();
      const willOpen = !dd.classList.contains('is-open');
      closeAllDropdowns();
      if (willOpen) {
        dd.classList.add('is-open');
        trigger.setAttribute('aria-expanded', 'true');
        menu.classList.remove('hidden');
      }
    });

    menu.addEventListener('click', (e) => {
      if (e.target.closest('button.menu-item, a.menu-item')) {
        closeAllDropdowns();
      }
    });
  });
  document.addEventListener('click', (e) => {
    if (!e.target.closest('[data-dropdown]')) {
      closeAllDropdowns();
    }
  });

  // Sidebars & tabs
  els.btnToggleLeft.addEventListener('click', toggleLeftSidebar);
  els.btnToggleRight.addEventListener('click', toggleRightSidebar);

  document.querySelectorAll('[data-left-tab]').forEach((btn) => {
    btn.addEventListener('click', () => setLeftTab(btn.dataset.leftTab));
  });
  document.querySelectorAll('[data-right-tab]').forEach((btn) => {
    btn.addEventListener('click', () => setRightTab(btn.dataset.rightTab));
  });

  // File opening
  const triggerOpen = () => els.fileOpenInput.click();
  els.btnOpen.addEventListener('click', triggerOpen);
  els.btnWelcomeOpen.addEventListener('click', triggerOpen);
  els.fileOpenInput.addEventListener('change', (e) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (file) openLocalFile(file);
  });

  // Merge modal
  const openMergeModal = () => {
    renderMergeQueue();
    openModal(els.modalMerge);
  };
  els.btnMerge.addEventListener('click', openMergeModal);
  els.btnWelcomeMerge.addEventListener('click', openMergeModal);
  els.btnMergeAddFiles.addEventListener('click', () => els.fileMergeInput.click());
  els.fileMergeInput.addEventListener('change', (e) => {
    const files = e.target.files;
    addFilesToMergeQueue(files);
    e.target.value = '';
  });
  els.btnConfirmMerge.addEventListener('click', confirmMerge);

  // Samples
  els.selectSample.addEventListener('change', () => {
    const kind = els.selectSample.value;
    els.selectSample.value = '';
    closeAllDropdowns();
    if (kind) loadSample(kind);
  });
  document.querySelectorAll('[data-sample-kind]').forEach((card) => {
    card.addEventListener('click', () => loadSample(card.dataset.sampleKind));
  });

  // De-Adobe buttons
  els.btnStrip.addEventListener('click', runStripRestrictions);
  els.btnNuke.addEventListener('click', () => openModal(els.modalNuke));
  els.btnConfirmNuke.addEventListener('click', runNukePipeline);
  els.btnXfa.addEventListener('click', runConvertXfa);
  els.btnPortfolio.addEventListener('click', runFlattenPortfolio);
  els.btnAutoDeadobe.addEventListener('click', runAutoDeAdobe);
  if (els.btnLockToggle) {
    els.btnLockToggle.addEventListener('click', runToggleLock);
  }
  if (els.btnUndo) {
    els.btnUndo.addEventListener('click', performUndo);
  }
  if (els.btnRedo) {
    els.btnRedo.addEventListener('click', performRedo);
  }

  // Tools
  els.btnInsertBlank.addEventListener('click', insertBlankPage);
  if (els.btnToolEditText) {
    els.btnToolEditText.addEventListener('click', () => {
      setTool(state.tool === 'edit-text' ? 'select' : 'edit-text');
    });
  }
  if (els.btnToolText) {
    els.btnToolText.addEventListener('click', () => {
      setTool(state.tool === 'text' ? 'select' : 'text');
    });
  }
  if (els.canvasOverlay) {
    els.canvasOverlay.addEventListener('click', (e) => {
      if (state.tool !== 'text') return;
      if (e.target !== els.canvasOverlay) return;
      startNewCanvasTextAt(e.clientX, e.clientY);
    });
  }

  els.btnWatermark.addEventListener('click', () => openModal(els.modalWatermark));
  els.wmOpacity.addEventListener('input', () => {
    els.wmOpacityVal.textContent = `${Math.round(Number(els.wmOpacity.value) * 100)}%`;
  });
  els.btnConfirmWatermark.addEventListener('click', applyWatermark);

  els.btnBates.addEventListener('click', () => openModal(els.modalBates));
  els.btnConfirmBates.addEventListener('click', applyBates);

  els.btnSplit.addEventListener('click', () => {
    if (!state.snapshot) return;
    const total = state.snapshot.page_count;
    els.splitStart.max = String(total);
    els.splitEnd.max = String(total);
    els.splitStart.value = String(state.currentPage + 1);
    els.splitEnd.value = String(total);
    openModal(els.modalSplit);
  });
  els.btnSplitOpen.addEventListener('click', () => extractRange(true));
  els.btnSplitDownload.addEventListener('click', () => extractRange(false));

  // Search
  const focusSearch = () => {
    if (window.innerWidth <= 860) {
      els.workspace.classList.add('mobile-show-left');
    } else {
      els.workspace.classList.remove('left-collapsed');
    }
    setLeftTab('search');
    els.searchInput.focus();
    els.searchInput.select();
  };
  els.btnSearchFocus.addEventListener('click', focusSearch);
  els.btnRunSearch.addEventListener('click', runSearch);
  els.searchInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      runSearch();
    }
  });
  els.searchCaseSensitive.addEventListener('change', () => {
    if (els.searchInput.value.trim()) runSearch();
  });

  // Zoom & Page nav
  els.btnZoomOut.addEventListener('click', () => setZoom(state.scale / 1.2));
  els.btnZoomIn.addEventListener('click', () => setZoom(state.scale * 1.2));
  els.btnZoomFit.addEventListener('click', () => {
    computeFitScale();
    renderCurrentPage();
  });

  els.btnPrevPage.addEventListener('click', () => goToPage(state.currentPage - 1));
  els.btnNextPage.addEventListener('click', () => goToPage(state.currentPage + 1));
  els.inputPageNum.addEventListener('change', () => {
    const target = Number(els.inputPageNum.value);
    if (Number.isFinite(target)) {
      goToPage(target - 1);
    }
  });

  // Download & Copy Text
  els.btnDownload.addEventListener('click', downloadCurrentPdf);
  els.btnCopyText.addEventListener('click', async () => {
    const text = els.extractedTextBox.textContent || '';
    try {
      await navigator.clipboard.writeText(text);
      showToast('Copied page text to clipboard.', 'ok', 2200);
    } catch {
      showToast('Clipboard copy blocked by browser.', 'warn');
    }
  });

  // Modal close buttons & backdrop click
  document.querySelectorAll('[data-close-modal]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const target = $(btn.dataset.closeModal);
      if (target) closeModal(target);
    });
  });
  document.querySelectorAll('.modal-backdrop').forEach((backdrop) => {
    backdrop.addEventListener('click', (e) => {
      if (e.target === backdrop) closeModal(backdrop);
    });
  });

  // Full-window Drag & Drop
  let dragDepth = 0;
  window.addEventListener('dragenter', (e) => {
    if (!e.dataTransfer?.types?.includes('Files')) return;
    e.preventDefault();
    dragDepth++;
    els.dropOverlay.classList.remove('hidden');
    els.welcomeDropzone.classList.add('drag-active');
  });
  window.addEventListener('dragover', (e) => {
    if (!e.dataTransfer?.types?.includes('Files')) return;
    e.preventDefault();
  });
  window.addEventListener('dragleave', (e) => {
    if (!e.dataTransfer?.types?.includes('Files')) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) {
      els.dropOverlay.classList.add('hidden');
      els.welcomeDropzone.classList.remove('drag-active');
    }
  });
  window.addEventListener('drop', (e) => {
    e.preventDefault();
    dragDepth = 0;
    els.dropOverlay.classList.add('hidden');
    els.welcomeDropzone.classList.remove('drag-active');

    const files = Array.from(e.dataTransfer?.files || []);
    if (files.length === 0) return;

    if (!els.modalMerge.classList.contains('hidden')) {
      addFilesToMergeQueue(files);
      return;
    }

    const pdfFile = files.find((f) => /\.pdf$/i.test(f.name) || f.type === 'application/pdf') || files[0];
    openLocalFile(pdfFile);
  });

  // Keyboard shortcuts
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      closeAllDropdowns();
      if (anyModalOpen()) {
        closeAllModals();
        return;
      }
      if (state.tool !== 'select') {
        setTool('select');
        return;
      }
    }

    const keyLower = (e.key || '').toLowerCase();
    if ((e.metaKey || e.ctrlKey) && keyLower === 'z' && !anyModalOpen()) {
      const activeTag = (document.activeElement?.tagName || '').toLowerCase();
      if (activeTag !== 'input' && activeTag !== 'textarea' && state.doc) {
        e.preventDefault();
        if (e.shiftKey) performRedo();
        else performUndo();
        return;
      }
    }
    if ((e.metaKey || e.ctrlKey) && keyLower === 'y' && !anyModalOpen()) {
      const activeTag = (document.activeElement?.tagName || '').toLowerCase();
      if (activeTag !== 'input' && activeTag !== 'textarea' && state.doc) {
        e.preventDefault();
        performRedo();
        return;
      }
    }

    if ((e.metaKey || e.ctrlKey) && keyLower === 'k') {
      if (state.doc) {
        e.preventDefault();
        focusSearch();
      }
      return;
    }

    const tag = (document.activeElement?.tagName || '').toLowerCase();
    if (tag === 'input' || tag === 'textarea' || tag === 'select' || anyModalOpen()) {
      return;
    }

    if (!state.doc) return;

    if (e.key === '/') {
      e.preventDefault();
      focusSearch();
    } else if ((e.key || '').toLowerCase() === 'e') {
      e.preventDefault();
      setTool(state.tool === 'edit-text' ? 'select' : 'edit-text');
    } else if ((e.key || '').toLowerCase() === 't') {
      e.preventDefault();
      setTool(state.tool === 'text' ? 'select' : 'text');
    } else if (e.key === 'ArrowLeft' || e.key === 'PageUp') {
      e.preventDefault();
      goToPage(state.currentPage - 1);
    } else if (e.key === 'ArrowRight' || e.key === 'PageDown') {
      e.preventDefault();
      goToPage(state.currentPage + 1);
    } else if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      setZoom(state.scale * 1.2);
    } else if (e.key === '-' || e.key === '_') {
      e.preventDefault();
      setZoom(state.scale / 1.2);
    } else if (e.key === '0') {
      e.preventDefault();
      computeFitScale();
      renderCurrentPage();
    }
  });

  // Warn before discarding unsaved edits (avoid freeing WASM on unload so bfcache works)
  window.addEventListener('beforeunload', (e) => {
    if (state.doc && state.doc.is_dirty()) {
      e.preventDefault();
      e.returnValue = '';
    }
  });
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

async function bootstrap() {
  bindEvents();
  setEngineControlsDisabled(true);

  state.wasmInitPromise = (async () => {
    try {
      await init();
      state.wasmReady = true;
      const ver = engine_version();
      els.engineVersionLabel.textContent = `Ready · pdf-wasm v${ver}`;
      els.engineVersionLabel.classList.remove('is-loading');
      els.engineVersionLabel.classList.add('is-ready');
      if (els.engineLoadingBar) {
        els.engineLoadingBar.classList.add('hidden');
      }
      setEngineControlsDisabled(false);
    } catch (err) {
      els.engineVersionLabel.textContent = 'Engine load failed';
      els.engineVersionLabel.classList.remove('is-loading');
      els.engineVersionLabel.classList.add('is-error');
      if (els.engineLoadingBar && els.engineLoadingText) {
        els.engineLoadingBar.classList.add('is-error');
        els.engineLoadingText.textContent = `Failed to load WebAssembly engine: ${errMsg(err)}`;
      }
      showToast(`Failed to initialize WebAssembly engine: ${errMsg(err)}`, 'danger', 0);
    }
  })();

  await state.wasmInitPromise;
  if (!state.wasmReady) return;

  const params = new URLSearchParams(window.location.search);
  if (params.get('handoff') === '1') {
    const record = await readAndClearHandoff();
    if (record && record.bytes) {
      await loadPdfBytes(record.bytes, record.name || 'handoff.pdf', { fitOnLoad: true });
      showToast(`Loaded ${record.name || 'document.pdf'}`, 'ok', 2800);
      return;
    }
  }

  const sampleParam = params.get('sample');
  if (sampleParam) {
    await loadSample(sampleParam);
  }
}

bootstrap();
