#!/usr/bin/env bash
# Builds the web version into web/dist:
#   orbital-holo_bg.wasm + orbital-holo.js (wasm-bindgen), index.html, and
#   data/gp.json + data/satcat.json if present in backend/cache.
#
# Needs: rustup target add wasm32-unknown-unknown
#        cargo install wasm-bindgen-cli --version <same as Cargo.lock>
#        wasm-opt (binaryen) version 120 or newer for a smaller download
#        (optional; older versions corrupt the output, so they're skipped)
#
# Try it locally: ./web/build.sh && python3 -m http.server -d web/dist 8000
set -euo pipefail

# Cargo resolves a relative CARGO_TARGET_DIR from wherever it runs (client/),
# but this script reads the output from the repo root. Make it absolute first,
# relative to where the script was started.
if [[ -n "${CARGO_TARGET_DIR:-}" && "$CARGO_TARGET_DIR" != /* ]]; then
    export CARGO_TARGET_DIR="$PWD/$CARGO_TARGET_DIR"
fi
cd "$(dirname "$0")/.."

OUT=web/dist
rm -rf "$OUT" && mkdir -p "$OUT/data"

echo "Building WebAssembly..."
(cd client && cargo build --release --target wasm32-unknown-unknown)
WASM="${CARGO_TARGET_DIR:-client/target}/wasm32-unknown-unknown/release/orbital-holo.wasm"

echo "Generating JS bindings..."
wasm-bindgen --target web --no-typescript --out-dir "$OUT" --out-name orbital-holo "$WASM"

WASM_OPT=${WASM_OPT:-wasm-opt}
opt_version=$("$WASM_OPT" --version 2>/dev/null | grep -oE '[0-9]+' | head -1 || true)
if [[ -n "$opt_version" && "$opt_version" -ge 120 ]]; then
    echo "Optimising size with wasm-opt $opt_version..."
    before=$(stat -c%s "$OUT/orbital-holo_bg.wasm")
    "$WASM_OPT" -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
        --enable-reference-types --enable-multivalue --enable-mutable-globals \
        "$OUT/orbital-holo_bg.wasm" -o "$OUT/orbital-holo_bg.wasm"
    after=$(stat -c%s "$OUT/orbital-holo_bg.wasm")
    echo "  $((before / 1024 / 1024)) MB -> $((after / 1024 / 1024)) MB"
elif [[ -n "$opt_version" ]]; then
    echo "wasm-opt $opt_version is too old (corrupts this build): skipping size optimisation"
else
    echo "wasm-opt not found: skipping size optimisation"
fi

# The page shows download progress; it needs the uncompressed size, since the
# server may gzip the file and Content-Length then gives the compressed size.
sed "s/__WASM_BYTES__/$(stat -c%s "$OUT/orbital-holo_bg.wasm")/" web/index.html > "$OUT/index.html"

# Local data for testing; the GitHub Action downloads fresh copies instead.
for pair in "active:gp" "satcat-active:satcat"; do
    src="backend/cache/${pair%%:*}.json"
    [[ -f "$src" ]] && cp "$src" "$OUT/data/${pair##*:}.json"
done

echo "Done: $OUT ($(du -sh "$OUT" | cut -f1))"
