# Xiaomi Redmi 5A (`riva`)

Target porting Mini OS + DockDroid ketiga (setelah `land`/mi8937 dan `begonia`).

- **Platform:** `../../platforms/qcom-msm8917/` (Qualcomm Snapdragon 425 / MSM8917,
  quad-core Cortex-A53 1,4 GHz satu cluster, Adreno 308, PMIC PM8937, kernel 4.9.262 `rova_defconfig`)
- **Layar:** IPS 5,0 inci 720×1280; **RAM:** 2/3 GB; **Storage:** eMMC 16/32 GB + microSD dedicated
- **Baterai:** 3000 mAh. **Android bawaan:** 7.1.2 (MIUI 9), kernel stock 3.18 (tidak dipakai sebagai basis — lihat platform)
- **Masuk fastboot:** matikan HP → tahan **Vol−** sambil colok USB (verifikasi di unit uji; `riva` tidak punya tombol Power yang bisa diandalkan di semua unit)
- **Debug bridge:** USB RNDIS seperti pola mi8937 (`CONFIG_USB_CONFIGFS_RNDIS=y` sudah aktif di `rova_defconfig`)

## Status porting

- [x] Profil perangkat & platform dibuat dari fakta terverifikasi (mainline
  `msm8917.dtsi`/`msm8917-xiaomi-riva.dts`, `rova_defconfig` 4.9.262, spesifikasi publik)
- [x] `device.toml` tuntas dipanen **tanpa HP fisik** dari file ROM yang terpasang:
  `fstab.qcom` vendor RROS riva (userdata f2fs, firmware mdss→vfat/ext4, sdcard `mmcblk1p1`),
  nama HAL vendor (`audio.primary.msm8937.so` → `audio_hal=msm8937`), DTB vendor (panel/sentuh).
  Sisa verifikasi live non-blocking: `sensor_axis`, audio host. Metode panen dari HP fisik
  (`adb shell`) tetap terdokumentasi di bawah bila ingin konfirmasi ulang.
- [x] `boot-meta.json` diisi dari `images/boot-RR.img` — boot image yang terpasang di unit pemilik
- [x] Kernel 4.9.262 dibangun berhasil (`kernel-Image.gz-dtb` 16,9MB, config terverifikasi, DTB S88505/`riva` ter-append)
- [x] Boot image final di-pack: `images/rust-os-xiaomi-riva.img` (22,9MB < partisi boot 64MiB) via `scripts/build-xiaomi-riva-boot.sh`
- [ ] Blob GPU Adreno 308 (64-bit) diekstrak ke `vendor-blobs/gpu-overlay/`
- [ ] Uji RAM (`fastboot boot`) lulus checklist sebelum flash permanen apa pun

## Cara mengisi profil dari HP (sekali jalan, read-only)

Hubungkan `riva` via USB (USB debugging aktif), lalu dari PC:

```powershell
# 1) Pemeriksa bawaan repo (tidak menulis apa pun, tanpa IMEI/serial):
04-mini-os\tools\check-device.ps1

# 2) Fakta yang belum ada di device.toml:
adb shell "tr '\0' ' ' < /proc/device-tree/compatible"       # cocokkan compatible
adb shell "ls -l /dev/block/by-name"                          # nomor partisi userdata/modem/dsp/persist
adb shell "getprop ro.hardware.egl; getprop ro.hardware.audio.primary"
adb shell "ls /sys/class/kgsl/kgsl-3d0; cat /sys/class/kgsl/kgsl-3d0/devfreq/governor"
adb shell "zcat /proc/config.gz 2>/dev/null | grep -E 'CONFIG_ANDROID_BINDERFS|CONFIG_EROFS|CONFIG_MDSS'"  # kernel stock (referensi)
```

Backup dulu (`boot.img` stock via Fastboot ROM resmi / `dd` dari recovery), cek baterai >30%,
baru bicarakan `fastboot boot`. **Jangan `fastboot flash boot` sebelum uji RAM lulus.**

## Struktur

- `device.toml`, `boot-meta.json` — konfigurasi hardware (TODO = belum terbaca dari HP).
- `vendor-blobs/` — blob khusus riva (`gpu-overlay/` Adreno 308 64-bit, `firmware/`, `wifi/`, `audio/`, `modules/`); lihat `vendor-blobs/README.md`. Jangan commit biner besar.
- `scripts/` — skrip khusus riva bila perlu (build generik memakai `04-mini-os\tools\build-device.ps1 -Device xiaomi-riva -Platform qcom-msm8917`).
- `images/` — output build lokal (`kernel-Image.gz-dtb`, `rust-os-xiaomi-riva.img`) — git-ignored.
- `archive/` — cadangan lama (stock boot/ramdisk) — git-ignored.

*(Skrip umum semua HP ada di `../../tools/`.)*
