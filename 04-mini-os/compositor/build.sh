#!/bin/sh
# Bangun compositor dan envd (bionic aarch64) dengan NDK resmi. Jalankan dari Git Bash.
# ANDROID_NDK boleh diisi; bawaan: folder di samping repo.
# DISPLAY_BACKEND=mdp (bawaan Qualcomm MDP5) atau hwc (generik DRM/HWC2).
set -e
cd "$(dirname "$0")"
NDK=${ANDROID_NDK:-"../../.Anything else/android-ndk-dl/android-ndk-r27c"}
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) NDKBIN=windows-x86_64; EXE=.exe ;;
    *)                     NDKBIN=linux-x86_64;   EXE= ;;
esac
# CC boleh diisi dari environment (mis. clang host arm64 + sysroot NDK di mesin
# yang toolchain NDK x86_64-nya tidak bisa jalan); bawaan tetap clang NDK.
CC=${CC:-"$NDK/toolchains/llvm/prebuilt/$NDKBIN/bin/clang$EXE"}
BACKEND=${DISPLAY_BACKEND:-mdp}
API=${COMPOSITOR_API:-33}
case "$BACKEND" in
    mdp) DISP_SRC="display_mdp.c" ;;
    hwc) DISP_SRC="display_hwc.c" ;;
    *) echo "DISPLAY_BACKEND tidak dikenal: $BACKEND (pilih mdp|hwc)" >&2; exit 2 ;;
esac
FLAGS="--target=aarch64-linux-android$API -O2 -Wall -Wextra -Wno-unused-parameter -s"
mkdir -p out
$CC $FLAGS main.c anim.c gpu.c scene.c fsr_pass.c bench3d.c "$DISP_SRC" ipc.c -ldl -llog -lm -o out/compositor
$CC $FLAGS envd.c -ldl -o out/envd
echo "$BACKEND" > out/backend.txt
