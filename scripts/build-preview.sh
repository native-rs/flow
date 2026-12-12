#!/usr/bin/env bash
# Linux cross build with the locked Rust dependencies, MinGW-w64 and NSIS 3.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd assets && x86_64-w64-mingw32-windres mark.rc -o mark-res.o)
target=x86_64-pc-windows-gnu
out=target/$target/release
cargo build --target "$target" --release --locked --bin Flow --target-dir target
# Locate the loader shipped with the exact crate pinned by Cargo.lock.
loader=$(cargo metadata --format-version 1 --locked --filter-platform "$target" | python3 -c '
import json,sys,pathlib
manifest,=[p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"]=="webview2-com-sys"]
print(pathlib.Path(manifest).parent/"x64"/"WebView2Loader.dll")')
cp "$loader" "$out/WebView2Loader.dll"
mkdir -p dist
makensis -V2 setup-preview.nsi
(cd dist && sha256sum Flow-Preview-Setup-0.2.2-x64.exe > SHA256.txt)
