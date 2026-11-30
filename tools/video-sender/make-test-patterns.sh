#!/bin/sh
# Makes the video files the sender's `source=file` mode plays: FFmpeg's moving testsrc2
# pattern (with its frame counter) as VP8, 1920x1080 at 30 fps for 30 s and at 60 fps for
# 15 s. Kept out of git (about 17 MB); run this once before using `source=file`.
# A 3840x2160 file is not made here: point ACCORDANCE_4K_FIXTURE at one (see the plan).
set -e
cd "$(dirname "$0")"
ffmpeg -y -v error -f lavfi -i testsrc2=size=1920x1080:rate=30:duration=30 \
    -c:v libvpx -b:v 2600k -deadline good -cpu-used 4 test-pattern.webm
ffmpeg -y -v error -f lavfi -i testsrc2=size=1920x1080:rate=60:duration=15 \
    -c:v libvpx -b:v 4000k -deadline good -cpu-used 4 test-pattern-60.webm
echo "made test-pattern.webm and test-pattern-60.webm"
