(() => {
  'use strict';

  const HANDOFF_DB = 'adobesucks_handoff';
  const HANDOFF_STORE = 'files';
  const HANDOFF_KEY = 'pending';

  // ---------------------------------------------------------------------------
  // IndexedDB Handoff -> ./app.html?handoff=1
  // ---------------------------------------------------------------------------

  function openHandoffDB() {
    return new Promise((resolve, reject) => {
      if (!('indexedDB' in window)) {
        reject(new Error('IndexedDB is not available in this browser.'));
        return;
      }
      const req = indexedDB.open(HANDOFF_DB, 1);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(HANDOFF_STORE)) {
          db.createObjectStore(HANDOFF_STORE);
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error || new Error('Failed to open handoff store.'));
    });
  }

  async function savePendingPdf(name, bytes) {
    const db = await openHandoffDB();
    try {
      await new Promise((resolve, reject) => {
        const tx = db.transaction(HANDOFF_STORE, 'readwrite');
        const store = tx.objectStore(HANDOFF_STORE);
        store.put({ name, bytes }, HANDOFF_KEY);
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error || new Error('Failed to save PDF to local handoff store.'));
        tx.onabort = () => reject(tx.error || new Error('Handoff transaction aborted.'));
      });
    } finally {
      db.close();
    }
  }

  function looksLikePdf(file, bytes) {
    if (bytes && bytes.length >= 5) {
      // Check for %PDF- header within first 1024 bytes (some PDFs have leading whitespace/junk)
      const limit = Math.min(bytes.length - 5, 1024);
      for (let i = 0; i <= limit; i++) {
        if (
          bytes[i] === 0x25 && // %
          bytes[i + 1] === 0x50 && // P
          bytes[i + 2] === 0x44 && // D
          bytes[i + 3] === 0x46 && // F
          bytes[i + 4] === 0x2d // -
        ) {
          return true;
        }
      }
    }
    const lower = (file.name || '').toLowerCase();
    return file.type === 'application/pdf' || lower.endsWith('.pdf');
  }

  function formatBytes(n) {
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${(n / (1024 * 1024)).toFixed(2)} MB`;
  }

  function initDropzone() {
    const dropzone = document.getElementById('hero-dropzone');
    const fileInput = document.getElementById('hero-file-input');
    const statusEl = document.getElementById('hero-dropzone-status');
    if (!dropzone || !fileInput || !statusEl) return;

    const setStatus = (msg, isError = false) => {
      statusEl.textContent = msg;
      statusEl.classList.toggle('is-error', isError);
    };

    const handleFile = async (file) => {
      if (!file) return;
      dropzone.classList.add('is-busy');
      setStatus(`Reading ${file.name} (${formatBytes(file.size)})...`);

      try {
        const buffer = await file.arrayBuffer();
        const bytes = new Uint8Array(buffer);

        if (!looksLikePdf(file, bytes)) {
          dropzone.classList.remove('is-busy');
          setStatus('That file does not look like a PDF. Please drop a .pdf file.', true);
          return;
        }

        setStatus('Handing off locally to Web Studio...');
        await savePendingPdf(file.name, bytes);
        window.location.href = './app.html?handoff=1';
      } catch (err) {
        dropzone.classList.remove('is-busy');
        setStatus(err && err.message ? err.message : 'Could not open PDF locally.', true);
      }
    };

    dropzone.addEventListener('click', (e) => {
      if (e.target === fileInput) return;
      fileInput.click();
    });

    dropzone.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        fileInput.click();
      }
    });

    fileInput.addEventListener('change', () => {
      const file = fileInput.files && fileInput.files[0];
      if (file) {
        handleFile(file);
        fileInput.value = '';
      }
    });

    let dragDepth = 0;

    dropzone.addEventListener('dragenter', (e) => {
      e.preventDefault();
      e.stopPropagation();
      dragDepth += 1;
      dropzone.classList.add('is-dragover');
    });

    dropzone.addEventListener('dragover', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.dataTransfer) {
        e.dataTransfer.dropEffect = 'copy';
      }
      dropzone.classList.add('is-dragover');
    });

    dropzone.addEventListener('dragleave', (e) => {
      e.preventDefault();
      e.stopPropagation();
      dragDepth = Math.max(0, dragDepth - 1);
      if (dragDepth === 0) {
        dropzone.classList.remove('is-dragover');
      }
    });

    dropzone.addEventListener('drop', (e) => {
      e.preventDefault();
      e.stopPropagation();
      dragDepth = 0;
      dropzone.classList.remove('is-dragover');
      const file = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
      if (file) {
        handleFile(file);
      }
    });

    // Prevent accidental full-page navigation when dragging a PDF near the dropzone
    window.addEventListener('dragover', (e) => {
      e.preventDefault();
    });
    window.addEventListener('drop', (e) => {
      if (!dropzone.contains(e.target)) {
        e.preventDefault();
      }
    });
  }

  // ---------------------------------------------------------------------------
  // CLI Showcase Tabs
  // ---------------------------------------------------------------------------

  function initCliTabs() {
    const tabs = Array.from(document.querySelectorAll('[data-cli-tab]'));
    const panels = Array.from(document.querySelectorAll('.terminal-panel'));
    const termCopyBtn = document.getElementById('terminal-copy-btn');
    if (!tabs.length) return;

    const activate = (tab) => {
      const targetId = `term-${tab.dataset.cliTab}`;
      const cmd = tab.dataset.cliCmd || '';

      tabs.forEach((t) => {
        const active = t === tab;
        t.classList.toggle('is-active', active);
        t.setAttribute('aria-selected', active ? 'true' : 'false');
        t.tabIndex = active ? 0 : -1;
      });

      panels.forEach((p) => {
        p.classList.toggle('is-active', p.id === targetId);
      });

      if (termCopyBtn && cmd) {
        termCopyBtn.setAttribute('data-copy', cmd);
      }
    };

    tabs.forEach((tab, idx) => {
      tab.addEventListener('click', (e) => {
        if (e.target.closest('.copy-btn')) return;
        activate(tab);
      });

      tab.addEventListener('keydown', (e) => {
        if (e.key === 'ArrowDown' || e.key === 'ArrowRight') {
          e.preventDefault();
          const next = tabs[(idx + 1) % tabs.length];
          activate(next);
          next.focus();
        } else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
          e.preventDefault();
          const prev = tabs[(idx - 1 + tabs.length) % tabs.length];
          activate(prev);
          prev.focus();
        } else if (e.key === 'Enter' || e.key === ' ') {
          if (e.target.closest('.copy-btn')) return;
          e.preventDefault();
          activate(tab);
        }
      });
    });
  }

  // ---------------------------------------------------------------------------
  // Copy-to-Clipboard Buttons
  // ---------------------------------------------------------------------------

  async function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return;
    }
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    document.execCommand('copy');
    document.body.removeChild(ta);
  }

  function initCopyButtons() {
    const buttons = document.querySelectorAll('[data-copy]');
    buttons.forEach((btn) => {
      let resetTimer = null;
      const label = btn.querySelector('span');
      const originalText = label ? label.textContent : 'Copy';

      btn.addEventListener('click', async (e) => {
        e.stopPropagation();
        const text = btn.getAttribute('data-copy');
        if (!text) return;

        try {
          await copyText(text);
          btn.classList.add('is-copied');
          if (label) label.textContent = 'Copied';

          if (resetTimer) clearTimeout(resetTimer);
          resetTimer = setTimeout(() => {
            btn.classList.remove('is-copied');
            if (label) label.textContent = originalText;
          }, 1800);
        } catch (_) {
          if (label) label.textContent = 'Failed';
          if (resetTimer) clearTimeout(resetTimer);
          resetTimer = setTimeout(() => {
            if (label) label.textContent = originalText;
          }, 1800);
        }
      });
    });
  }

  // ---------------------------------------------------------------------------
  // Boot
  // ---------------------------------------------------------------------------

  document.addEventListener('DOMContentLoaded', () => {
    initDropzone();
    initCliTabs();
    initCopyButtons();
  });
})();
