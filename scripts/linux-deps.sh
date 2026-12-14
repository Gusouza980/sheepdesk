#!/bin/sh
# Bibliotecas para compilar no Ubuntu/Debian. Rode com sudo.
# Node.js LTS e Rust (rustup) são instalados à parte; veja o README.
set -e
apt-get update
apt-get install -y build-essential curl wget file pkg-config \
  libwebkit2gtk-4.1-dev libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev xdg-utils
