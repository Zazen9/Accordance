#!/usr/bin/env bash
# Inspect the actual AppImage payload before uploading it. Never print its contents.
set -euo pipefail
root=${1:?expected an extracted AppImage directory}
exe="$root/usr/bin/accordance"
test -x "$exe"
symbols=$(mktemp)
trap 'rm -f "$symbols"' EXIT
nm -C --defined-only "$exe" > "$symbols"
for symbol in 'NvEncoder::' 'NvDecoder::'; do
    if ! grep -Fq "$symbol" "$symbols"; then
        echo "::error::Missing packaged $symbol implementation"
        exit 1
    fi
done
if [[ "${TARGET_ARCH:?}" == x86_64 ]]; then
    grep -Fq 'webrtc::VAAPIVideoEncoderFactory::IsSupported()' "$symbols"
fi
if ! grep -aFq 'This software contains source code provided by NVIDIA Corporation' "$exe"; then
    echo "::error::Missing NVIDIA attribution"
    exit 1
fi
unexpected=$(find "$root" \( -iname '*.h' -o -iname '*.hpp' -o -iname '*.cpp' \
    -o -iname '*.c' -o -iname '*.cc' -o -iname '*.cu' -o -iname '*.cxx' \
    -o -iname '*.cuh' -o -iname '*.o' -o -iname '*.a' -o -iname '*.log' \
    -o -iname 'NvCodec' -o -name '.git' \) -print -quit)
if [[ -n "$unexpected" ]]; then
    echo "::error::Unexpected build inputs in AppImage"
    exit 1
fi
echo "Verified packaged NVIDIA encoder, decoder and attribution on $TARGET_ARCH."
