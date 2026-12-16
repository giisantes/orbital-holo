#!/usr/bin/env bash
# Builds the web version into web/dist:
#   orbital-holo_bg.wasm + orbital-holo.js (wasm-bindgen), index.html, and
#   data/gp.json + data/satcat.json if present in backend/cache.
#
# Needs: rustup target add wasm32-unknown-unknown
#        cargo install wasm-bindgen-cli --version <same as Cargo.lock>
#        wasm-opt (from binaryen) for a smaller download (optional)
#
# Try it locally: ./web/build.sh && python3 -m http.server -d web/dist 8000
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=web/dist
rm -rf "$OUT" && mkdir -p "$OUT/data"

echo "Building WebAssembly..."
(cd client && cargo build --release --target wasm32-unknown-unknown)
WASM=client/target/wasm32-unknown-unknown/release/orbital-holo.wasm

echo "Generating JS bindings..."
wasm-bindgen --target web --no-typescript --out-dir "$OUT" --out-name orbital-holo "$WASM"

if command -v wasm-opt >/dev/null; then
    echo "Optimising size..."
    before=$(stat -c%s "$OUT/orbital-holo_bg.wasm")
    wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
        "$OUT/orbital-holo_bg.wasm" -o "$OUT/orbital-holo_bg.wasm"
    after=$(stat -c%s "$OUT/orbital-holo_bg.wasm")
    echo "  $((before / 1024 / 1024)) MB -> $((after / 1024 / 1024)) MB"
else
    echo "wasm-opt not found: skipping size optimisation"
fi

cp web/index.html "$OUT/"

# Local data for testing; the GitHub Action downloads fresh copies instead.
for pair in "active:gp" "satcat-active:satcat"; do
    src="backend/cache/${pair%%:*}.json"
    [[ -f "$src" ]] && cp "$src" "$OUT/data/${pair##*:}.json"
done

echo "Done: $OUT ($(du -sh "$OUT" | cut -f1))"
