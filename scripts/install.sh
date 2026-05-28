#!/usr/bin/env sh
set -eu

script_dir=$(CDPATH= cd "$(dirname "$0")" && pwd)
project_dir=$(CDPATH= cd "$script_dir/.." && pwd)

if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo is required to build obsvm" >&2
    echo "install Rust from https://rustup.rs/ or use your system package manager" >&2
    exit 1
fi

prefix=${OBSVM_INSTALL_PREFIX:-"${HOME:?HOME is not set}/.local"}
bin_dir=${OBSVM_INSTALL_BIN_DIR:-"$prefix/bin"}
binary=$project_dir/target/release/obsvm

echo "building obsvm release binary"
cargo build --manifest-path "$project_dir/Cargo.toml" --release

mkdir -p "$bin_dir"
install -m 755 "$binary" "$bin_dir/obsvm"

echo "installed obsvm to $bin_dir/obsvm"

case ":${PATH:-}:" in
    *":$bin_dir:"*) ;;
    *)
        echo "warning: $bin_dir is not on PATH" >&2
        echo "add this to your shell profile:" >&2
        echo "  export PATH=\"$bin_dir:\$PATH\"" >&2
        ;;
esac
