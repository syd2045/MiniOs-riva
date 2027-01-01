#!/usr/bin/env bash
# Siapkan program userspace statis aarch64 untuk initramfs: busybox (sh, df, ip,
# udhcpc, killall, ntpd), iw, wpa_supplicant, wpa_cli.
#   bash build-netbins.sh <folder-hasil>
# Butuh: aarch64-linux-gnu-gcc, make, flex, bison, pkg-config, dpkg-deb, curl.
# Sumber dari arsip Ubuntu, dikunci dengan sha256.
set -euo pipefail
OUT=$(mkdir -p "$1" && cd "$1" && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
CROSS=aarch64-linux-gnu
A=http://archive.ubuntu.com/ubuntu/pool/main
P=http://ports.ubuntu.com/ubuntu-ports/pool/main
BB=busybox-static_1.36.1-6ubuntu3.1_arm64.deb

get() { curl -fsSL --retry 3 "$1" -o "$W/${1##*/}"; echo "$2  $W/${1##*/}" | sha256sum -c - >/dev/null; }
get "$P/b/busybox/$BB" d96535e0402c011e0ee43449799df2f4504d44b842e4f2b3a6cbc845508eaafc
get "$A/libn/libnl3/libnl3_3.7.0.orig.tar.gz" 9fe43ccbeeea72c653bdcf8c93332583135cda46a79507bfd0a483bb57f65939
get "$A/i/iw/iw_6.9.orig.tar.xz" 3f2db22ad41c675242b98ae3942dbf3112548c60a42ff739210f2de4e98e4894
get "$A/w/wpa/wpa_2.10.orig.tar.xz" b39f85be9d8fd58adee1acae3735ec0a1f7bdc460fe3f6fd76a1d57e9ac910c6

dpkg-deb -x "$W/$BB" "$W/bb"
cp "$(find "$W/bb" -type f -name busybox | head -1)" "$OUT/busybox"

mkdir "$W/libnl" "$W/iw" "$W/wpa"
tar -xf "$W"/libnl3_*.tar.gz -C "$W/libnl" --strip-components=1
tar -xf "$W"/iw_*.tar.xz -C "$W/iw" --strip-components=1
tar -xf "$W"/wpa_*.tar.xz -C "$W/wpa" --strip-components=1

NL=$W/nl
(
    cd "$W/libnl"
    [ -x configure ] || ./autogen.sh
    ./configure --host=$CROSS --prefix="$NL" --disable-shared --enable-static --disable-cli >/dev/null
    make -j"$(nproc)" >/dev/null
    make install >/dev/null
)
export PKG_CONFIG_LIBDIR=$NL/lib/pkgconfig

make -C "$W/iw" -j"$(nproc)" CC=$CROSS-gcc LDFLAGS=-static PKG_CONFIG=pkg-config >/dev/null

cat > "$W/wpa/wpa_supplicant/.config" <<CFG
CONFIG_DRIVER_NL80211=y
CONFIG_LIBNL32=y
CONFIG_CTRL_IFACE=y
CONFIG_BACKEND=file
CONFIG_TLS=internal
CONFIG_CRYPTO=internal
CONFIG_INTERNAL_LIBTOMMATH=y
CONFIG_NO_RANDOM_POOL=y
CFLAGS += -I$NL/include/libnl3
LDFLAGS += -static -L$NL/lib
LIBS += -lpthread -lm
CFG
make -C "$W/wpa/wpa_supplicant" -j"$(nproc)" CC=$CROSS-gcc wpa_supplicant wpa_cli >/dev/null

cp "$W/iw/iw" "$W/wpa/wpa_supplicant/wpa_supplicant" "$W/wpa/wpa_supplicant/wpa_cli" "$OUT/"
$CROSS-strip "$OUT/iw" "$OUT/wpa_supplicant" "$OUT/wpa_cli"
ls -l "$OUT"
