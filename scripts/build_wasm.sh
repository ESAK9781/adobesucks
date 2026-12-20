#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
WASM_PATH="${TARGET_DIR}/wasm32-unknown-unknown/release/pdf_wasm.wasm"
OUT_DIR="${REPO_ROOT}/web/pkg"

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "error: wasm-bindgen-cli not found on PATH." >&2
  echo "Install it with: cargo install --locked wasm-bindgen-cli --version 0.2.130" >&2
  exit 1
fi

echo "==> Building pdf-wasm (wasm32-unknown-unknown, release)..."
cd "${REPO_ROOT}"
cargo build --locked -p pdf-wasm --target wasm32-unknown-unknown --release

if [[ ! -f "${WASM_PATH}" ]]; then
  echo "error: expected wasm artifact not found at ${WASM_PATH}" >&2
  exit 1
fi

echo "==> Running wasm-bindgen -> ${OUT_DIR}..."
mkdir -p "${OUT_DIR}" "${REPO_ROOT}/web/assets"
wasm-bindgen \
  --target web \
  --out-dir "${OUT_DIR}" \
  "${WASM_PATH}"

if command -v wasm-opt >/dev/null 2>&1; then
  echo "==> Optimizing bundle with wasm-opt -Oz..."
  if ! wasm-opt -Oz \
    --enable-bulk-memory \
    --enable-reference-types \
    --enable-nontrapping-float-to-int \
    "${OUT_DIR}/pdf_wasm_bg.wasm" \
    -o "${OUT_DIR}/pdf_wasm_bg.wasm"; then
    echo "warning: wasm-opt failed (older binaryen?); keeping unoptimized wasm" >&2
  fi
else
  echo "==> Skipping wasm-opt (not found on PATH)"
fi

echo "==> Syncing static assets..."
cp "${REPO_ROOT}/assets/logo.png" "${REPO_ROOT}/web/assets/logo.png"
touch "${REPO_ROOT}/web/.nojekyll"

echo "==> Bundle summary:"
ls -lh "${OUT_DIR}/pdf_wasm_bg.wasm" "${OUT_DIR}/pdf_wasm.js"
if command -v gzip >/dev/null 2>&1; then
  GZIP_BYTES="$(gzip -c "${OUT_DIR}/pdf_wasm_bg.wasm" | wc -c | tr -d ' ')"
  GZIP_KB="$(( (GZIP_BYTES + 512) / 1024 ))"
  echo "    pdf_wasm_bg.wasm (gzip): ~${GZIP_KB} KB (${GZIP_BYTES} bytes)"
fi

echo ""
echo "==> Done! Preview locally with:"
echo "    python3 -m http.server 8080 -d web"
