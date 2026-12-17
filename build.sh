#!/usr/bin/env bash
set -euo pipefail

mode=${1:-build}
case "$mode" in
    build|--prepare|--rebuild) ;;
    *) printf 'Usage: %s [--prepare|--rebuild]\n' "$0" >&2; exit 2 ;;
esac
repo=$(dirname -- "$(realpath -- "${BASH_SOURCE[0]}")")
cd -- "$repo"
source ./decklock.lock
cache="$repo/.build"
mkdir -p -- "$cache"
exec 9>"$cache/build.lock"
flock 9

fingerprint=$(
    {
        sha256sum decklock.lock patches/decklock-integration.patch patches/greeter-exit.patch
        find overlay -type f -print0 | sort -z | xargs -0 sha256sum
    } | sha256sum | cut -d ' ' -f 1
)
stamp="$cache/bin/source-fingerprint"
if [[ "$mode" == build && -x "$cache/bin/decklock" && -r "$stamp"
    && "$(<"$stamp")" = "$fingerprint" ]]; then
    printf 'Using %s\n' "$cache/bin/decklock"
    exit 0
fi
if [[ "$mode" != --prepare ]] && ! command -v cargo >/dev/null 2>&1; then
    printf 'Cargo is required to build Clockwork. Install Rust 1.93 or later and ensure cargo is on PATH.\n' >&2
    printf 'On Arch Linux, install the toolchain with: sudo pacman -S --needed rust\n' >&2
    exit 1
fi

tree="$cache/source-$fingerprint"
if [[ ! -d "$tree" ]]; then
    upstream="$cache/upstream.git"
    if [[ ! -d "$upstream/objects" ]]; then
        git init --quiet --bare "$upstream"
    fi
    if ! git --git-dir="$upstream" cat-file -e "$DECKLOCK_REV^{commit}" 2>/dev/null; then
        git --git-dir="$upstream" fetch --no-tags --depth=1 "$DECKLOCK_URL" "$DECKLOCK_REV" >&2
    fi
    temp=$(mktemp -d -- "$cache/source.XXXXXX")
    trap 'rm -rf -- "$temp"' EXIT
    git --git-dir="$upstream" archive "$DECKLOCK_REV" | tar -xf - -C "$temp"
    GIT_CEILING_DIRECTORIES="$cache" git -C "$temp" apply "$repo/patches/decklock-integration.patch"
    GIT_CEILING_DIRECTORIES="$cache" git -C "$temp" apply "$repo/patches/greeter-exit.patch"
    cp -a -- "$repo/overlay/." "$temp/"
    mv -T -- "$temp" "$tree"
    trap - EXIT
fi
if [[ "$mode" == --prepare ]]; then
    printf '%s\n' "$tree"
    exit 0
fi

export CARGO_TARGET_DIR="$cache/target"
cargo build --manifest-path "$tree/Cargo.toml" --locked --release --bin decklock
mkdir -p -- "$cache/bin"
binary=$(mktemp -- "$cache/bin/decklock.XXXXXX")
stamp_tmp=$(mktemp -- "$cache/bin/source-fingerprint.XXXXXX")
trap 'rm -f -- "$binary" "$stamp_tmp"' EXIT
install -m755 -- "$CARGO_TARGET_DIR/release/decklock" "$binary"
printf '%s\n' "$fingerprint" > "$stamp_tmp"
# Invalidate the stamp before publishing so an interrupted update cannot reuse a stale build.
rm -f -- "$stamp"
mv -f -- "$binary" "$cache/bin/decklock"
mv -f -- "$stamp_tmp" "$stamp"
printf 'Built %s\n' "$cache/bin/decklock"
