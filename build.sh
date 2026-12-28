#!/bin/bash
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
cv="$PWD/.localcv/usr"
lib="$cv/lib/x86_64-linux-gnu"
sdl=/usr/lib/x86_64-linux-gnu/libSDL2-2.0.so.0
test -r "$sdl" || { echo "Install libsdl2-2.0-0" >&2; exit 1; }
ln -sf "$sdl" "$lib/libSDL2.so"
export OPENCV_LINK_LIBS=opencv_objdetect,opencv_dnn,opencv_imgproc,opencv_core OPENCV_LINK_PATHS="$lib" OPENCV_INCLUDE_PATHS="$cv/include/opencv4,$cv/include/x86_64-linux-gnu/opencv4"
export LD_LIBRARY_PATH="$lib:$lib/openblas-pthread" OPENBLAS_NUM_THREADS=1
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu/libclang-21.so.21
cargo "$@"
