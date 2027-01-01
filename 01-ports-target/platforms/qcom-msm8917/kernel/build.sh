#!/bin/sh
# Bangun kernel MSM8917 (riva/rolex) dari nol. Jalankan di Linux (WSL "os-project"):
#   sh build.sh [folder-kerja]
# Hasil: <folder-kerja>/kernel-Image.gz-dtb
# Basis: rova_defconfig (4.9.262 CAF) + minios.fragment folder ini.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=${1:-/root/kernel-riva}
SRC=$WORK/src
OUT=$WORK/out
DEFCONFIG=${DEFCONFIG:-rova_defconfig}
# REPO_LOKAL=<source kernel yang sudah ada> mengambil dari disk, tanpa internet.
# CATATAN toolchain: kernel 4.9 era CAF paling aman dengan gcc aarch64-linux-gnu-
# yang tidak terlalu baru. Clang/lld versi sangat baru kemungkinan gagal di
# source setua ini — verifikasi saat build pertama, jangan ditebak.
# GNU Make WAJIB <= 4.3: make 4.4 menolak rule
# "$(single-used-m): $(obj)/%.o:" di scripts/Makefile.build (dipakai object
# komposit built-in techpack audio) dengan error
# "prerequisites cannot be defined in recipes". Ubuntu 22.04/WSL lama = 4.3 (aman);
# 24.04 = 4.4 (perlu make 4.3 lokal di PATH depan, seperti MAKE43 di mesin ini).
# CROSS_COMPILE="" (kosong) = build native di host arm64.
CROSS=${CROSS_COMPILE-aarch64-linux-gnu-}

grep -v '^#' "$HERE/SUMBER.txt" | grep -v '^$' | while read -r dir repo commit patch; do
    dst=$SRC; [ "$dir" = . ] || dst=$SRC/$dir
    [ -d "$dst/.git" ] && continue
    [ -n "${REPO_LOKAL:-}" ] && repo=file://$REPO_LOKAL/$dir
    mkdir -p "$dst"
    git init -q "$dst"
    git -C "$dst" fetch -q --depth 1 "$repo" "$commit"
    git -C "$dst" checkout -q FETCH_HEAD
    # SUMBER.txt baris cadangan (referensi) sengaja diawali '#', tidak di-fetch.
    [ "$patch" = - ] || for p in "$HERE/patches/$patch"/*.patch; do
        [ -e "$p" ] || continue
        git -C "$dst" apply "$p"
    done
done

mkdir -p "$OUT"
# Kbuild techpack CAF memakai AUDIO_BLD_DIR := $(shell pwd)/kernel/msm-4.9
# (asumsi layout Android: $TOP/kernel/msm-4.9). Pada build O=, pwd adalah
# $OUT, jadi symlink ini membuat path itu menunjuk kembali ke source tree.
SRCABS=$(cd "$SRC" && pwd)
mkdir -p "$OUT/kernel"
ln -sfn "$SRCABS" "$OUT/kernel/msm-4.9"
make -C "$SRC" O="$OUT" ARCH=arm64 CROSS_COMPILE=$CROSS "$DEFCONFIG"

# Gabungkan fragment Mini OS + DockDroid, lalu rapikan dependensi.
if [ -x "$SRC/scripts/kconfig/merge_config.sh" ]; then
    sh "$SRC/scripts/kconfig/merge_config.sh" -m -O "$OUT" "$OUT/.config" "$HERE/minios.fragment"
else
    cat "$HERE/minios.fragment" >> "$OUT/.config"
fi
make -C "$SRC" O="$OUT" ARCH=arm64 CROSS_COMPILE=$CROSS olddefconfig

# CONFIG_BUILD_ARM64_APPENDED_DTB_IMAGE=y di rova_defconfig: target Image.gz-dtb
# menempelkan DTB board (rolex/riva) ke Image.gz; bootloader memilih DTB yang
# board-id/msm-id cocok (xiaomi,riva / qcom,msm8917).
# KCFLAGS boleh diisi dari environment (mis. menurunkan error gcc baru di
# source 4.9 lama: KCFLAGS=-Wno-error=implicit-function-declaration).
# HOSTCFLAGS bawaan "-O2 -fcommon": gcc >= 10 menolak duplikat yylloc di dtc
# lama (-fno-common), -fcommon mengembalikan perilaku lama dengan aman.
# JOBS boleh diisi untuk membatasi paralelisme di mesin RAM kecil.
# Bawaan KCFLAGS: -Wno-error=* untuk gcc >= 14 (source 4.9 lama) dan
# -march=armv8-a+crc — kernel menambahkan -march=armv8-a polos SETELAH
# CFLAGS per-file, sehingga crc32-arm64.o kehilangan ekstensi crc dan GAS
# menolak instruksi crc32*. KCFLAGS di-append terakhir, jadi di sinilah
# +crc harus dipasang. Cortex-A53 MSM8917 mendukung CRC32.
DEFKCFLAGS="-Wno-error=implicit-function-declaration -Wno-error=implicit-int -Wno-error=incompatible-pointer-types -Wno-error=int-conversion -march=armv8-a+crc"
# -Wno-error=return-mismatch hanya dikenal GCC >= 14. Di GCC < 14 (mis.
# gcc-13 Ubuntu 24.04), nama tak dikenal itu memicu warning opsi yang oleh
# -Werror bawaan tree CAF dipromosikan jadi error — tes cc-option untuk
# -fstack-protector-strong pun gagal dengan pesan menyesatkan
# "not supported by compiler" (terbukti di GitHub Actions; GCC 15 lokal aman).
GCCMAJ=$(${CROSS}gcc -dumpversion 2>/dev/null | cut -d. -f1)
case "$GCCMAJ" in ''|*[!0-9]*) GCCMAJ=99 ;; esac
if [ "$GCCMAJ" -ge 14 ]; then
    DEFKCFLAGS="$DEFKCFLAGS -Wno-error=return-mismatch"
fi
make -C "$SRC" O="$OUT" ARCH=arm64 CROSS_COMPILE=$CROSS KCFLAGS="${KCFLAGS:-$DEFKCFLAGS}" HOSTCFLAGS="${HOSTCFLAGS:--O2 -fcommon}" -j"${JOBS:-$(nproc)}" Image.gz-dtb

IMG="$OUT/arch/arm64/boot/Image.gz-dtb"
if [ ! -f "$IMG" ]; then
    # Fallback manual: Image.gz + dtb riva hasil `make dtbs`.
    make -C "$SRC" O="$OUT" ARCH=arm64 CROSS_COMPILE=$CROSS dtbs
    DTB=$(find "$OUT/arch/arm64/boot/dts" -name '*riva*.dtb' | head -n 1)
    [ -n "$DTB" ] || { echo "DTB riva tidak ditemukan di $OUT/arch/arm64/boot/dts" >&2; exit 1; }
    cat "$OUT/arch/arm64/boot/Image.gz" "$DTB" > "$WORK/kernel-Image.gz-dtb"
else
    cp "$IMG" "$WORK/kernel-Image.gz-dtb"
fi

# Bukti konfigurasi hasil build (salin ke folder ini setelah terverifikasi).
cp "$OUT/.config" "$WORK/config-hasil-build"
echo "Selesai: $WORK/kernel-Image.gz-dtb"
echo "Config hasil build: $WORK/config-hasil-build (cek CONFIG_* wajib di sana)"
