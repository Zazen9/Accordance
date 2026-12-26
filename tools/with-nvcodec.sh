#!/usr/bin/env bash
# Opt-in local Linux build. Keep private sources and credentials out of the public tree.
set -euo pipefail
if (( $# == 0 )); then
    echo "Usage: tools/with-nvcodec.sh cargo build --locked -p app --no-default-features --features native,vaapi" >&2
    exit 2
fi
repo=${ACCORDANCE_NVCODEC_REPO:-https://github.com/Zazen9/Accordance-NvCodec.git}
if [[ -d "$repo" ]]; then
    repo=$(cd "$repo" && pwd)
fi
original_umask=$(umask)
umask 077
revision=9b0147a89320236f9e7e4d11dd5a3c61e2ec1ce2
cache=${XDG_CACHE_HOME:-"$HOME/.cache"}/accordance/nvcodec
sdk="$cache/$revision"
if [[ ! -d "$sdk" ]]; then
    mkdir -p "$cache"
    stage=$(mktemp -d "$cache/fetch.XXXXXXXX")
    trap 'rm -rf -- "$stage"' EXIT
    git init -q "$stage"
    git -C "$stage" fetch --quiet --no-tags --depth=1 -- "$repo" "$revision"
    git -C "$stage" checkout --quiet --detach "$revision"
    mv -Tn "$stage" "$sdk"
    if [[ -d "$stage" ]]; then
        echo "Another build fetched the SDK. Retry the command." >&2
        exit 1
    fi
    trap - EXIT
fi
actual=$(git -C "$sdk" rev-parse HEAD)
changes=$(git -C "$sdk" status --porcelain --untracked-files=all --ignored)
if [[ "$actual" != "$revision" || -n "$changes" ]]; then
    echo "Unexpected or modified NvCodec checkout at $sdk" >&2
    exit 1
fi
umask "$original_umask"
export ACCORDANCE_NVCODEC_DIR="$sdk"
exec "$@"
