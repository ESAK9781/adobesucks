/* ==========================================================================
   adobesucks — About & Downloads Page Interactivity
   - OS / Architecture auto-detection for recommended desktop download
   - Live GitHub Releases API integration with graceful fallback
   - Accessible screenshot lightbox modal (zero innerHTML)
   - Copy-to-clipboard for CLI/build commands
   ========================================================================== */

(() => {
  'use strict';

  const RELEASES_API_URL = 'https://api.github.com/repos/ESAK9781/adobesucks/releases/latest';
  const RELEASES_FALLBACK_URL = 'https://github.com/ESAK9781/adobesucks/releases';

  const ALLOWED_URL_PREFIXES = [
    'https://github.com/',
    'https://objects.githubusercontent.com/',
  ];

  function isSafeGitHubUrl(url) {
    if (typeof url !== 'string' || url.length === 0) {
      return false;
    }
    return ALLOWED_URL_PREFIXES.some((prefix) => url.startsWith(prefix));
  }

  function formatBytes(bytes) {
    if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes <= 0) {
      return '';
    }
    const units = ['B', 'KB', 'MB', 'GB'];
    let value = bytes;
    let unitIndex = 0;
    while (value >= 1024 && unitIndex < units.length - 1) {
      value /= 1024;
      unitIndex += 1;
    }
    const precision = unitIndex === 0 ? 0 : value >= 100 ? 0 : 1;
    return `${value.toFixed(precision)} ${units[unitIndex]}`;
  }

  function formatDate(isoString) {
    if (typeof isoString !== 'string' || !isoString) {
      return '';
    }
    const parsed = new Date(isoString);
    if (Number.isNaN(parsed.getTime())) {
      return '';
    }
    try {
      return new Intl.DateTimeFormat(undefined, {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      }).format(parsed);
    } catch {
      return parsed.toISOString().slice(0, 10);
    }
  }

  /* ------------------------------------------------------------------------
     1. OS & Architecture Detection
     ------------------------------------------------------------------------ */

  function detectMacAppleSiliconHint() {
    try {
      const canvas = document.createElement('canvas');
      const gl = canvas.getContext('webgl') || canvas.getContext('experimental-webgl');
      if (!gl) {
        return null;
      }
      const ext = gl.getExtension('WEBGL_debug_renderer_info');
      const renderer = ext
        ? String(gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) || '')
        : String(gl.getParameter(gl.RENDERER) || '');
      const lower = renderer.toLowerCase();
      if (lower.includes('apple m') || (lower.includes('apple') && lower.includes('gpu'))) {
        return 'macos-arm64';
      }
      if (lower.includes('intel') || lower.includes('amd') || lower.includes('radeon')) {
        return 'macos-x86_64';
      }
    } catch {
      // Ignore WebGL probe failures.
    }
    return null;
  }

  async function detectPlatformKey() {
    const ua = String(navigator.userAgent || '');
    const uaLower = ua.toLowerCase();
    const platform = String(navigator.platform || '').toLowerCase();

    // Skip recommending desktop installers on phones/tablets.
    if (/android|iphone|ipad|ipod/.test(uaLower)) {
      return null;
    }

    const uaData = navigator.userAgentData;
    if (uaData && typeof uaData.getHighEntropyValues === 'function') {
      try {
        const hints = await uaData.getHighEntropyValues(['architecture', 'platform']);
        const hintPlatform = String(hints.platform || uaData.platform || '').toLowerCase();
        const hintArch = String(hints.architecture || '').toLowerCase();

        if (hintPlatform.includes('mac')) {
          if (hintArch.includes('arm')) {
            return 'macos-arm64';
          }
          if (hintArch.includes('x86')) {
            return 'macos-x86_64';
          }
          return detectMacAppleSiliconHint() || 'macos-arm64';
        }
        if (hintPlatform.includes('win')) {
          return 'windows-x86_64';
        }
        if (hintPlatform.includes('linux')) {
          return 'linux-x86_64';
        }
      } catch {
        // Fall through to UA string heuristics.
      }
    }

    if (platform.includes('mac') || uaLower.includes('mac os x') || uaLower.includes('macintosh')) {
      return detectMacAppleSiliconHint() || 'macos-arm64';
    }
    if (platform.includes('win') || uaLower.includes('windows')) {
      return 'windows-x86_64';
    }
    if (platform.includes('linux') || uaLower.includes('linux')) {
      return 'linux-x86_64';
    }

    return null;
  }

  async function highlightRecommendedPlatform() {
    const detected = await detectPlatformKey();
    if (!detected) {
      return;
    }

    const card = document.querySelector(`[data-platform="${detected}"]`);
    if (!card) {
      return;
    }

    card.classList.add('is-recommended');
    const badge = card.querySelector('.download-rec-badge');
    if (badge) {
      badge.textContent = 'Recommended';
    }
    const btn = card.querySelector('.download-btn');
    if (btn) {
      btn.classList.add('btn-primary');
    }
  }

  /* ------------------------------------------------------------------------
     2. GitHub Releases Latest Fetch & Wire-Up
     ------------------------------------------------------------------------ */

  function applyFallbackReleasesState(reasonText) {
    const versionBadge = document.getElementById('release-version-badge');
    const statusText = document.getElementById('release-status-text');
    const statusLink = document.getElementById('release-status-link');

    if (versionBadge) {
      versionBadge.textContent = 'GitHub Releases';
      versionBadge.classList.remove('badge-ok');
      versionBadge.classList.add('badge-accent');
    }
    if (statusText) {
      statusText.textContent = reasonText;
    }
    if (statusLink && isSafeGitHubUrl(RELEASES_FALLBACK_URL)) {
      statusLink.setAttribute('href', RELEASES_FALLBACK_URL);
      statusLink.textContent = 'View Releases on GitHub';
    }

    const cards = document.querySelectorAll('[data-asset-name]');
    cards.forEach((card) => {
      const btn = card.querySelector('.download-btn');
      const sizeEl = card.querySelector('.download-asset-size');
      if (btn && isSafeGitHubUrl(RELEASES_FALLBACK_URL)) {
        btn.setAttribute('href', RELEASES_FALLBACK_URL);
        btn.textContent = 'View on GitHub Releases';
      }
      if (sizeEl) {
        sizeEl.textContent = 'GitHub Release';
      }
    });
  }

  async function loadLatestRelease() {
    const versionBadge = document.getElementById('release-version-badge');
    const statusText = document.getElementById('release-status-text');
    const statusLink = document.getElementById('release-status-link');

    try {
      const response = await fetch(RELEASES_API_URL, {
        headers: {
          Accept: 'application/vnd.github+json',
        },
      });

      if (!response.ok) {
        applyFallbackReleasesState(
          'Pre-built binaries appear automatically on each tagged GitHub Release — or build from source below.'
        );
        return;
      }

      const release = await response.json();
      const tag = typeof release.tag_name === 'string' && release.tag_name.trim()
        ? release.tag_name.trim()
        : 'Latest';
      const published = formatDate(release.published_at);
      const releaseHtmlUrl = isSafeGitHubUrl(release.html_url)
        ? release.html_url
        : RELEASES_FALLBACK_URL;

      if (versionBadge) {
        versionBadge.textContent = tag;
        versionBadge.classList.remove('badge-accent');
        versionBadge.classList.add('badge-ok');
      }
      if (statusText) {
        statusText.textContent = published
          ? `Latest GitHub Release published ${published}`
          : 'Latest GitHub Release available for direct download';
      }
      if (statusLink) {
        statusLink.setAttribute('href', releaseHtmlUrl);
        statusLink.textContent = `Release notes (${tag})`;
      }

      const assets = Array.isArray(release.assets) ? release.assets : [];
      const assetByName = new Map();
      assets.forEach((asset) => {
        if (asset && typeof asset.name === 'string') {
          assetByName.set(asset.name, asset);
        }
      });

      const cards = document.querySelectorAll('[data-asset-name]');
      cards.forEach((card) => {
        const expectedName = card.getAttribute('data-asset-name') || '';
        const btn = card.querySelector('.download-btn');
        const sizeEl = card.querySelector('.download-asset-size');
        const matched = assetByName.get(expectedName);

        if (matched && isSafeGitHubUrl(matched.browser_download_url)) {
          if (btn) {
            btn.setAttribute('href', matched.browser_download_url);
            btn.textContent = `Download ${tag}`;
          }
          if (sizeEl) {
            const sizeLabel = formatBytes(matched.size);
            sizeEl.textContent = sizeLabel || tag;
          }
        } else {
          if (btn) {
            btn.setAttribute('href', releaseHtmlUrl);
            btn.textContent = `View ${tag} on GitHub`;
          }
          if (sizeEl) {
            sizeEl.textContent = 'See release assets';
          }
        }
      });
    } catch {
      applyFallbackReleasesState(
        'Pre-built binaries appear automatically on each tagged GitHub Release — or build from source below.'
      );
    }
  }

  /* ------------------------------------------------------------------------
     3. Screenshot Lightbox Modal (zero innerHTML)
     ------------------------------------------------------------------------ */

  function initLightbox() {
    const lightbox = document.getElementById('shot-lightbox');
    const lightboxImg = document.getElementById('lightbox-img');
    const lightboxTitle = document.getElementById('lightbox-title');
    const lightboxCaption = document.getElementById('lightbox-caption');
    const closeBtn = document.getElementById('lightbox-close');
    const triggers = document.querySelectorAll('[data-lightbox-trigger]');

    if (!lightbox || !lightboxImg || !lightboxTitle || !lightboxCaption || !closeBtn) {
      return;
    }

    let lastFocused = null;

    function openLightbox(trigger) {
      const img = trigger.querySelector('img');
      if (!img) {
        return;
      }

      const src = img.getAttribute('src') || '';
      const alt = img.getAttribute('alt') || '';
      const title = trigger.getAttribute('data-lightbox-title') || alt;
      const caption = trigger.getAttribute('data-lightbox-caption') || '';

      lastFocused = document.activeElement;
      lightboxImg.setAttribute('src', src);
      lightboxImg.setAttribute('alt', alt);
      lightboxTitle.textContent = title;
      lightboxCaption.textContent = caption;

      lightbox.classList.add('is-open');
      lightbox.setAttribute('aria-hidden', 'false');
      document.body.style.overflow = 'hidden';
      closeBtn.focus();
    }

    function closeLightbox() {
      if (!lightbox.classList.contains('is-open')) {
        return;
      }
      lightbox.classList.remove('is-open');
      lightbox.setAttribute('aria-hidden', 'true');
      document.body.style.overflow = '';
      if (lastFocused && typeof lastFocused.focus === 'function') {
        lastFocused.focus();
      }
    }

    triggers.forEach((trigger) => {
      trigger.addEventListener('click', () => openLightbox(trigger));
    });

    closeBtn.addEventListener('click', closeLightbox);

    lightbox.addEventListener('click', (event) => {
      if (event.target === lightbox) {
        closeLightbox();
      }
    });

    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && lightbox.classList.contains('is-open')) {
        closeLightbox();
      }
    });
  }

  /* ------------------------------------------------------------------------
     4. Copy Buttons
     ------------------------------------------------------------------------ */

  function initCopyButtons() {
    const buttons = document.querySelectorAll('.copy-btn[data-copy]');
    buttons.forEach((btn) => {
      btn.addEventListener('click', async () => {
        const text = btn.getAttribute('data-copy') || '';
        if (!text) {
          return;
        }
        const label = btn.querySelector('span') || btn;
        const original = label.textContent;

        try {
          if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
            await navigator.clipboard.writeText(text);
          } else {
            const area = document.createElement('textarea');
            area.value = text;
            area.setAttribute('readonly', '');
            area.style.position = 'fixed';
            area.style.opacity = '0';
            document.body.appendChild(area);
            area.select();
            document.execCommand('copy');
            document.body.removeChild(area);
          }
          btn.classList.add('is-copied');
          label.textContent = 'Copied';
          window.setTimeout(() => {
            btn.classList.remove('is-copied');
            label.textContent = original;
          }, 1600);
        } catch {
          // Ignore clipboard errors gracefully.
        }
      });
    });
  }

  /* ------------------------------------------------------------------------
     Boot
     ------------------------------------------------------------------------ */

  document.addEventListener('DOMContentLoaded', () => {
    highlightRecommendedPlatform();
    loadLatestRelease();
    initLightbox();
    initCopyButtons();
  });
})();
