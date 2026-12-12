#!/usr/bin/env bash
# Linux cross build with the locked Rust dependencies, MinGW-w64 and NSIS 3.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd assets && x86_64-w64-mingw32-windres mark.rc -o mark-res.o)
target=x86_64-pc-windows-gnu
out=target/$target/release
cargo build --target "$target" --release --locked --bin Flow --target-dir target
mkdir -p dist
makensis -V2 setup-preview.nsi
(cd dist && sha256sum Flow-Preview-Setup-0.3.0-x64.exe > SHA256.txt)
