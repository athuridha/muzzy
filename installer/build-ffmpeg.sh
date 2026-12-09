#!/usr/bin/env bash
set -euo pipefail

if [[ ${MSYSTEM:-} != UCRT64 || $# != 2 ]]; then
    echo "Run under MSYS2 UCRT64: bash build-ffmpeg.sh <FFmpeg source> <build directory>" >&2
    exit 2
fi

source_dir=$(cd "$1" && pwd)
mkdir -p "$2"
cd "$2"

"$source_dir/configure" \
    --arch=x86_64 --target-os=mingw32 \
    --disable-autodetect --disable-everything --disable-doc --disable-debug \
    --disable-ffplay --disable-ffprobe \
    --disable-shared --enable-static --enable-small \
    --enable-gpl --enable-version3 --extra-version=muzzy \
    --pkg-config-flags=--static --extra-ldflags=-static --extra-libs='-lstdc++ -lwinpthread' \
    --enable-network --enable-libsrt --enable-libx264 \
    --enable-ffnvcodec --enable-nvenc --enable-amf --enable-libvpl \
    --enable-d3d11va --enable-dxva2 \
    --enable-indev=gdigrab,lavfi \
    --enable-protocol=pipe,libsrt,file \
    --enable-demuxer=aac,pcm_f32le,mpegts --enable-bsf=extract_extradata \
    --enable-muxer=mpegts,null \
    --enable-filter=aresample,color,ddagrab,format,hwdownload,pad,scale,setsar,sine,testsrc2 \
    --enable-decoder=aac,bmp,h264,pcm_f32le,pcm_s16le,rawvideo,wrapped_avframe \
    --enable-encoder=aac,h264_amf,h264_nvenc,h264_qsv,libx264,pcm_s16le,wrapped_avframe \
    --enable-parser=aac,h264

# SRT's pkg-config file names the shared GCC runtime explicitly.
# Let the compiler select its static runtime for the final link.
sed -i -E 's/[[:blank:]]+-lgcc_s([[:blank:]]|$)/\1/g' ffbuild/config.mak
make -j"${MUZZY_BUILD_JOBS:-8}" ffmpeg.exe
