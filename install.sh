#!/bin/sh
# Installer for filc-tui, a terminal client for https://filc.petrik.hu
#
#   curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/mikidev06/filc-tui/main/install.sh | sh
#
# Environment variables:
#   FILC_TUI_INSTALL_DIR  where to put the binary (default: ~/.local/bin)
#   FILC_TUI_VERSION      release tag to install, e.g. v0.1.0 (default: latest)
#   FILC_TUI_BASE_URL     override the download location (for testing)
#
# Everything runs inside main(), so a partially downloaded script does nothing.

set -eu

REPO="mikidev06/filc-tui"
BIN="filc-tui"

say() { printf '\033[1;36mfilc-tui:\033[0m %s\n' "$1"; }
err() { printf '\033[1;31mfilc-tui: error:\033[0m %s\n' "$1" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

download() { # url dest
    if has curl; then
        curl --proto '=https' --tlsv1.2 -fsSL "$1" -o "$2"
    elif has wget; then
        wget --https-only -q "$1" -O "$2"
    else
        err "need curl or wget to download files"
    fi
}

detect_target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) return 1 ;;
    esac
    case "$os" in
        Linux) echo "$arch-unknown-linux-musl" ;;
        Darwin) echo "$arch-apple-darwin" ;;
        *) return 1 ;;
    esac
}

verify_checksum() { # file checksum_file
    expected=$(cut -d ' ' -f 1 "$2")
    if has sha256sum; then
        actual=$(sha256sum "$1" | cut -d ' ' -f 1)
    elif has shasum; then
        actual=$(shasum -a 256 "$1" | cut -d ' ' -f 1)
    else
        say "sha256sum not found, skipping checksum verification"
        return 0
    fi
    [ "$expected" = "$actual" ] || err "checksum mismatch for $(basename "$1")"
}

install_from_source() {
    if ! has cargo; then
        err "no prebuilt binary for $(uname -s) $(uname -m), and cargo is not installed.
Install Rust from https://rustup.rs and run this installer again."
    fi
    say "no prebuilt binary for this platform, building from source with cargo…"
    root=$(mktemp -d)
    cargo install --git "https://github.com/$REPO" --root "$root" --locked
    mkdir -p "$INSTALL_DIR"
    mv "$root/bin/$BIN" "$INSTALL_DIR/$BIN"
    rm -rf "$root"
}

main() {
    INSTALL_DIR="${FILC_TUI_INSTALL_DIR:-$HOME/.local/bin}"
    version="${FILC_TUI_VERSION:-latest}"

    if ! target=$(detect_target); then
        install_from_source
        finish
        return
    fi

    if [ -n "${FILC_TUI_BASE_URL:-}" ]; then
        base="$FILC_TUI_BASE_URL"
    elif [ "$version" = latest ]; then
        base="https://github.com/$REPO/releases/latest/download"
    else
        base="https://github.com/$REPO/releases/download/$version"
    fi
    archive="$BIN-$target.tar.gz"

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT

    say "downloading $archive ($version)…"
    download "$base/$archive" "$tmp/$archive" || err "download failed: $base/$archive"
    download "$base/$archive.sha256" "$tmp/$archive.sha256" || err "download failed: $base/$archive.sha256"
    verify_checksum "$tmp/$archive" "$tmp/$archive.sha256"

    tar -xzf "$tmp/$archive" -C "$tmp"
    mkdir -p "$INSTALL_DIR"
    # Install via a temporary name so a running copy is replaced atomically.
    cp "$tmp/$BIN" "$INSTALL_DIR/.$BIN.new"
    chmod 755 "$INSTALL_DIR/.$BIN.new"
    mv "$INSTALL_DIR/.$BIN.new" "$INSTALL_DIR/$BIN"

    finish
}

finish() {
    say "installed to $INSTALL_DIR/$BIN"
    case ":$PATH:" in
        *":$INSTALL_DIR:"*) say "run it with: $BIN" ;;
        *)
            say "$INSTALL_DIR is not on your PATH. Add this to your shell config:"
            printf '\n    export PATH="%s:$PATH"\n\n' "$INSTALL_DIR"
            ;;
    esac
    say "to uninstall, delete $INSTALL_DIR/$BIN and ~/.config/filc-tui"
}

main "$@"
