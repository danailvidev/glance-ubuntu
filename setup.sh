#!/bin/bash
set -eu
cd "$(dirname "$0")"
umask 077
mkdir -p .localcv
if [[ ! -f .localcv/usr/include/opencv4/opencv2/objdetect.hpp ]]; then
 (cd .localcv
 apt-get download libopencv-{objdetect,core,imgproc,dnn,calib3d,features2d,flann}{410,-dev} libtbb12 libopenblas0-pthread libgfortran5
 for f in *.deb; do dpkg-deb -x "$f" .; done)
fi
mkdir -p models
fetch() {
  dest=models/${1##*/}
  if ! printf '%s  %s\n' "$2" "$dest" | sha256sum --status -c -; then
    curl -fsSL "https://media.githubusercontent.com/media/opencv/opencv_zoo/main/models/$1" -o "$dest.part"
    printf '%s  %s\n' "$2" "$dest.part" | sha256sum -c -
    mv "$dest.part" "$dest"
  fi
}
fetch face_detection_yunet/face_detection_yunet_2023mar.onnx 8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4
fetch face_recognition_sface/face_recognition_sface_2021dec.onnx 0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79
bash tests/bridge.sh
bash build.sh test --locked --release
bash build.sh build --locked --release
base="$HOME/.local/lib/glance"
lib=.localcv/usr/lib/x86_64-linux-gnu
mkdir -p "$base"/{lib,models} "$HOME/.local/bin" "$HOME/.config/systemd/user"
install -m 600 "$lib"/libopencv_*.so.410 "$lib"/openblas-pthread/libopenblas.so.0 "$lib"/libtbb.so.12 "$lib"/libgfortran.so.5 "$base/lib/"
install -m 600 models/face_detection_yunet_2023mar.onnx models/face_recognition_sface_2021dec.onnx "$base/models/"
bash install-prompt.sh
install -m 700 target/release/glance "$base/glance"
install -m 700 launcher "$HOME/.local/bin/glance"
bash install-desktop.sh
"$HOME/.local/bin/glance" doctor
install -m 600 glance.service "$HOME/.config/systemd/user/glance.service"
systemctl --user daemon-reload
systemctl --user enable glance.service
systemctl --user restart glance.service
systemctl --user is-active glance.service
