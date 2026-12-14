#!/bin/sh
# Gera os pacotes .deb, .rpm e .AppImage.
set -e
cd "$(dirname "$0")/.."
# A variável vale mais que o .cargo/config.toml, que só serve para a máquina Windows.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/src-tauri/target}"
# node_modules copiado do Windows tem binários errados; o ci reinstala do zero.
npm ci
npm run tauri build
echo
echo "Pacotes em: $CARGO_TARGET_DIR/release/bundle"
