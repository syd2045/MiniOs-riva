#!/usr/bin/env bash
# Build boot image Mini OS untuk Xiaomi Redmi 5A (riva) di mesin Linux/WSL.
# Padanan Linux dari 04-mini-os/tools/build-device.ps1 (yang tetap digembok
# oleh TODO di device.toml; skrip ini sama, plus flag eksplisit --allow-todo
# untuk artefak uji berlabel UNVERIFIED).
#
# Pakai:
#   bash build-xiaomi-riva-boot.sh              # wajib device.toml bebas TODO
#   bash build-xiaomi-riva-boot.sh --allow-todo # artefak uji UNVERIFIED (JANGAN flash)
#
# Environment opsional:
#   KERNEL_IMG=/path/kernel-Image.gz-dtb  (bawaan: $HOME/kernel-riva/kernel-Image.gz-dtb)
#   CARGO_TARGET_DIR=$HOME/minios-target  CARGO_BUILD_JOBS=3
#   ANDROID_NDK=... CC=... COMPOSITOR_API=29 (bawaan compositor: API 29 untuk vendor A10)
set -euo pipefail

HERE=$(cd "$(dirname "$0")/.." && pwd)
WS=$(cd "$HERE/../../.." && pwd)
MINIOS=$WS/04-mini-os
DOCK=$WS/02-dockdroid
TOOLS=$WS/01-ports-target/tools
IMAGES=$HERE/images
STAGING=$IMAGES/rootfs-staging

ALLOW_TODO=0
[ "${1:-}" = "--allow-todo" ] && ALLOW_TODO=1
OUT_NAME=rust-os-xiaomi-riva.img
if [ "$ALLOW_TODO" = 1 ]; then OUT_NAME=rust-os-xiaomi-riva-UNVERIFIED.img; fi

export PATH="$HOME/.cargo/bin:$PATH"
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-stable}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3}
MINIOS_TARGET=${CARGO_TARGET_DIR:-$HOME/minios-target}
DOCK_TARGET=${DOCK_TARGET:-$HOME/dockdroid-target}
KERNEL_IMG=${KERNEL_IMG:-$HOME/kernel-riva/kernel-Image.gz-dtb}

[ -f "$KERNEL_IMG" ] || { echo "kernel tidak ditemukan: $KERNEL_IMG (set KERNEL_IMG)" >&2; exit 1; }
[ -f "$HERE/boot-meta.json" ] || { echo "boot-meta.json tidak ada" >&2; exit 1; }

if grep -q '\bTODO\b' "$HERE/device.toml"; then
    if [ "$ALLOW_TODO" != 1 ]; then
        echo "device.toml masih berisi TODO — lengkapi dari HP asli dulu," >&2
        echo "atau jalankan dengan --allow-todo untuk artefak uji UNVERIFIED." >&2
        exit 1
    fi
    echo "[!] PERINGATAN: device.toml masih TODO — output DITANDAI UNVERIFIED, JANGAN di-flash permanen." >&2
fi

# Backend compositor wajib mdp (cek backend.txt bila sudah pernah dibangun).
if [ -f "$MINIOS/compositor/out/backend.txt" ] && [ "$(cat "$MINIOS/compositor/out/backend.txt")" != "mdp" ]; then
    echo "compositor/out bukan backend mdp — bangun ulang:" >&2
    echo "  DISPLAY_BACKEND=mdp COMPOSITOR_API=\${COMPOSITOR_API:-29} sh $MINIOS/compositor/build.sh" >&2
    exit 1
fi

echo "[1/4] Build os-init (profile ukur, aarch64 musl)..."
CARGO_TARGET_DIR=$MINIOS_TARGET cargo build --profile ukur \
    --target aarch64-unknown-linux-musl -p os-init --manifest-path "$MINIOS/Cargo.toml"

echo "[2/4] Build dockdroid (release, aarch64 musl)..."
CARGO_TARGET_DIR=$DOCK_TARGET cargo build --release \
    --target aarch64-unknown-linux-musl -p dockdroid-cli --manifest-path "$DOCK/Cargo.toml"

echo "[3/4] Stage initramfs..."
rm -rf "$STAGING"
mkdir -p "$STAGING/etc" "$STAGING/root/gpu"
cp "$MINIOS_TARGET/aarch64-unknown-linux-musl/ukur/os-init" "$STAGING/init"
cp "$HERE/device.toml" "$STAGING/etc/device.toml"
cp "$DOCK_TARGET/aarch64-unknown-linux-musl/release/dockdroid" "$STAGING/root/dockdroid"
cp "$MINIOS/compositor/out/compositor" "$MINIOS/compositor/out/envd" "$STAGING/root/gpu/"
cp "$MINIOS/compositor/start.sh" "$STAGING/root/gpu/start.sh"

# Program userspace yang dipanggil OS (shell, df, Wi-Fi).
NETBINS=$IMAGES/netbins
[ -x "$NETBINS/wpa_supplicant" ] || bash "$HERE/scripts/build-netbins.sh" "$NETBINS"
mkdir -p "$STAGING/bin" "$STAGING/sbin" "$STAGING/usr/bin" "$STAGING/usr/sbin" \
    "$STAGING/etc/udhcpc" "$STAGING/tmp"
cp "$NETBINS/busybox" "$STAGING/bin/busybox"
cp "$NETBINS/wpa_supplicant" "$NETBINS/wpa_cli" "$STAGING/sbin/"
cp "$NETBINS/iw" "$STAGING/usr/sbin/iw"
for a in sh df ls cat cp mv rm mkdir mount umount grep sed ps kill dmesg sleep timeout chroot stat head touch chmod mknod nc; do
    ln -s /bin/busybox "$STAGING/bin/$a"
done
for a in ip udhcpc; do ln -s /bin/busybox "$STAGING/sbin/$a"; done
ln -s /bin/busybox "$STAGING/usr/bin/killall"
cp "$HERE/scripts/udhcpc.script" "$STAGING/etc/udhcpc/default.script"
chmod 755 "$STAGING/etc/udhcpc/default.script"

FW_SRC=$HERE/vendor-blobs/firmware
if [ -d "$FW_SRC" ]; then
    mkdir -p "$STAGING/lib/firmware"
    cp -R "$FW_SRC"/. "$STAGING/lib/firmware/"
fi

echo "[4/4] Pack initramfs + boot image..."
python3 "$MINIOS/tools/pack-initramfs.py" "$STAGING" "$IMAGES/xiaomi-riva-initramfs.cpio.gz"
python3 "$TOOLS/bootimg_tool.py" pack "$HERE/boot-meta.json" "$KERNEL_IMG" \
    "$IMAGES/xiaomi-riva-initramfs.cpio.gz" "$IMAGES/$OUT_NAME"

echo "[OK] $IMAGES/$OUT_NAME"
sha256sum "$IMAGES/$OUT_NAME" "$KERNEL_IMG"
echo "Uji RAM dulu (JANGAN flash permanen sebelum lulus checklist): fastboot boot $OUT_NAME"
