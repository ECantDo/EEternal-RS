#!/usr/bin/env bash
# Builds the browser engine into www/pkg. Needs nightly + rust-src (rust-toolchain.toml installs them) and
# wasm-bindgen-cli matching Cargo.toml's wasm-bindgen: `cargo install wasm-bindgen-cli --version 0.2.129`
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
wasm-bindgen --target web --out-dir www/pkg target/wasm32-unknown-unknown/release/eeternal_wasm.wasm
ls -la www/pkg/eeternal_wasm_bg.wasm
