#!/bin/sh
# Builds the check page into tools/web-voice-check/pkg; serve tools/web-voice-check over
# http (for example `python3 -m http.server 8766 -d tools/web-voice-check`) and open it.
set -e
cd "$(dirname "$0")/../.."
cargo build -p web-voice-check --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --out-dir tools/web-voice-check/pkg \
    target/wasm32-unknown-unknown/debug/web_voice_check.wasm
