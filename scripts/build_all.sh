#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

echo "==> Running core crate tests..."
cargo test -p manhwa-ext-sdk -p manhwa-ext-multisrc -p manhwa-ext-host

echo "==> Collecting template + extension packages..."
PKGS=()
for cargo_toml in templates/*/Cargo.toml sources/*/*/Cargo.toml; do
    [ -f "$cargo_toml" ] || continue
    pkg=$(grep -m1 '^name' "$cargo_toml" | sed -E 's/.*"([^"]+)".*/\1/')
    PKGS+=(-p "$pkg")
done

echo "==> Building $((${#PKGS[@]} / 2)) WASM modules in release mode..."
cargo build --release --target wasm32-unknown-unknown "${PKGS[@]}"

echo "==> Collecting .wasm artifacts into dist/wasm..."
rm -rf dist/wasm
mkdir -p dist/wasm
for cargo_toml in templates/*/Cargo.toml sources/*/*/Cargo.toml; do
    [ -f "$cargo_toml" ] || continue
    pkg=$(grep -m1 '^name' "$cargo_toml" | sed -E 's/.*"([^"]+)".*/\1/')
    wasm_src="target/wasm32-unknown-unknown/release/${pkg//-/_}.wasm"
    cp "$wasm_src" "dist/wasm/${pkg}.wasm"
done

echo "==> Building manhwa-ext CLI..."
cargo build --release -p manhwa-ext-cli

echo "==> Generating dist/all.min.json and dist/index.min.json..."
CATALOG_ARGS=()
for cat_file in catalog/*.json; do
    [ -f "$cat_file" ] || continue
    CATALOG_ARGS+=(--catalog "$cat_file")
done
target/release/manhwa-ext index --wasm-dir dist/wasm --output dist/all.min.json --prefix wasm "${CATALOG_ARGS[@]}"
cp dist/all.min.json dist/index.min.json

echo "==> Built $(ls dist/wasm/*.wasm | wc -l) WASM binaries successfully!"
