# Checklist Porting — `xiaomi-riva` (Redmi 5A, MSM8917)

Acuan lengkap: [Porting Docs Readme.md](../../Porting%20Docs%20Readme.md) ·
Panduan: [01-ports-target/README.md](../../README.md)

## Tahap 1 — Hardware & Bootloader
- [x] Arsitektur `arm64-v8a`: Snapdragon 425 MSM8917 quad-core Cortex-A53 (fakta publik + mainline `msm8917.dtsi`)
- [x] Layar 720×1280 IPS, GPU Adreno 308, RAM 2/3 GB, eMMC 16/32 GB (spesifikasi publik)
- [x] Bootloader unlocked (UBL) — dilaporkan pemilik device (unit uji berjalan)
- [x] Varian RAM 2 GB — dilaporkan pemilik device (`zram_mb=1024` di `device.toml` sudah selaras)
- [x] Kondisi unit uji: cusrom Android 10 + firmware Nougat — dilaporkan pemilik device (kernel A10 `riva` berbasis 4.9, sejalan dengan platform `qcom-msm8917`); versi cusrom persis tetap dicatat saat panen data
- [ ] Treble & versi Android unit uji dicatat dari HP (stock 7.1.2 non-Treble; kernel 4.9 `rova` yang dipakai)
- [ ] Cek `/proc/config.gz` & `/proc/filesystems` unit uji
- [ ] Cek baterai (`capacity` > 30% & `voltage_now` normal)

## Tahap 2 — Backup Anti-Brick
- [x] Fastboot ROM stock MIUI `riva` terkonfirmasi tersedia di PC pemilik dan pasti booting — restore path = `flash_all` (bootloader sudah UBL)
- [x] Backup `boot.img` per-unit **di-skip atas keputusan pemilik** (2026): yang di-flash hanya partisi `boot`, partisi lain tidak disentuh; konsekuensinya cusrom A10 saat ini tidak ikut ter-backup
- [ ] Verifikasi isi arsip ROM stock (`boot.img`, `dtbo.img` bila ada, `flash_all.bat`) saat pertama kali dibutuhkan untuk restore

## Tahap 3 — Profil Perangkat
- [x] Isi `boot-meta.json` dari header `boot-RR.img` — **boot image yang terpasang di unit `riva` pemilik** (via `bootimg_tool.py unpack`): header v0, page 2048, kernel `0x80008000`, ramdisk `0x81000000`, tags `0x80000100`, `bootdevice=7824900.sdhci`. Terkonfirmasi silang identik dengan boot.img crDroid A10 `riva`. File `images/boot-RR.img` juga berfungsi sebagai cadangan boot yang terpasang saat ini.
- [x] Partisi & firmware dipanen **tanpa HP fisik**: `fstab.qcom` vendor RROS riva (userdata f2fs, modem→firmware_mnt vfat, dsp ext4, persist ext4, sdcard=`mmcblk1p1`) + resolusi PARTNAME os-init untuk nomor `mmcblk0pNN`
- [x] `sys_nodes` pola keluarga CAF (entri absen dilewati aman), `subsys_boot` kosong by-design, `sensor_axis=portrait` (belum terverifikasi live — non-blocking) → semua **TODO** di `device.toml` tuntas
- [ ] Verifikasi `ui_pipe`/`app_pipe` MDP5 MSM8917 (layar menyala tanpa pipe salah)

## Tahap 4 & 5 — Kernel (`platforms/qcom-msm8917/kernel/`)
- [x] `SUMBER.txt` terisi: Thagoo `platform_kernel_xiaomi_msm8917` branch `lineage-18.1` @ `3ce15c9f58c8670fd0c8ce74f6464f86d77e6cec` (4.9.262)
- [x] `minios.fragment` dibuat (UTS/PID/IPC/NET NS, SYSVIPC, VETH, binderfs, RD_LZ4)
- [x] Build pertama **berhasil** (`EXIT=0`, `kernel-Image.gz-dtb` 16.901.723 byte) — error toolchain yang teratasi: `bc` path `/home/`, crc32 `-march=+crc`, HOSTCFLAGS `-fcommon`, layout techpack `AUDIO_BLD_DIR` (symlink `out/kernel/msm-4.9` di `build.sh`), GNU Make 4.4 menolak rule `single-used-m` (pakai Make 4.3)
- [x] Verifikasi `.config` hasil build: semua `CONFIG_*` wajib =y (NAMESPACES/PID/IPC/UTS/NET NS, SYSVIPC, CGROUPS+FREEZER, OVERLAY_FS, BINDER_IPC+6 devices fallback, ZRAM, RNDIS, MDSS, KGSL, PRONTO). Binderfs & EROFS TIDAK ada di 4.9.262 (terdokumentasi — pakai ext4 + binder multi-node)
- [x] `.config` hasil build disimpan ke `kernel/config` sebagai bukti
- [x] DTB ter-append terverifikasi: 12 DTB, termasuk `msm8917-S88505.dtb` (**riva**, `qcom,board-id=<0x1000b 2>`) — bootloader memilih via board-id; compatible DTB vendor adalah `qcom,msm8917-qrd-sku5 … qcom,msm8917` (profil cocok via `qcom,msm8917`)
- [x] Derivasi `ui_pipe`/`app_pipe` dari source vendor: `pipe_ndx` = BIT(sspp) (`mdss_mdp_layer.c`), enum 4.9 RGB0=3 → `ui_pipe=8`, VIG0=0 → `app_pipe=1` (tetap wajib dibuktikan saat boot pertama)

## Tahap 6 & 7 — Display, HAL & GPU Overlay
- [x] Display backend = `mdp` (MDSS MDP5 vendor: `CONFIG_FB_MSM_MDSS=y`, mainline `qcom,msm8917-mdp5`)
- [x] Compositor dibangun (API 29, backend `mdp`): `04-mini-os/compositor/out/{compositor,envd}` — clang host arm64 + sysroot NDK (toolchain NDK x86-64 tidak jalan di host arm64)
- [ ] Ekstrak blob GPU Adreno 308 64-bit (`lib64/egl/libEGL_adreno.so`, gralloc) ke `vendor-blobs/gpu-overlay/` + catat SHA256 di `blobs-manifest.json`
- [ ] Firmware Wi-Fi (WCNSS Pronto) & audio terverifikasi di `/lib/firmware`

## Tahap 8, 9 & 10 — Runtime, Uji RAM & Flash
- [ ] Pakai ulang `02-dockdroid/android-runtime/arm64/` generik (tanpa patch string `waydroid`) — binary `dockdroid` sudah terbundel di initramfs (`/root/dockdroid`); images ROM dipasang terpisah saat runtime diuji
- [ ] `validate-device.ps1 -Device xiaomi-riva -Platform qcom-msm8917` lulus tanpa FAIL — **belum dijalankan** (butuh PowerShell di PC; FAIL EROFS memang diharapkan, didokumentasikan)
- [x] Build boot image final via `scripts/build-xiaomi-riva-boot.sh` (tanpa flag darurat): `images/rust-os-xiaomi-riva.img` (22.890.496 byte, SHA256 `aec12927…b851`) — unpack balik terverifikasi (kernel identik, ramdisk 13 entri benar). Artefak `UNVERIFIED` sebelumnya tetap ada sebagai bukti build awal
- [ ] Uji RAM (`fastboot boot`): layar menyala & tampilan depan Mini OS muncul di layar fisik
- [ ] Sentuhan layar (Goodix/FocalTech sesuai unit), USB RNDIS, SSH berjalan
- [ ] `/run/os-gpu.log` bersih (0 baris `LAMBAT`)
- [ ] DockDroid status `READY` & bisa buka/tutup app (tampil di layar depan, bukan background)
- [ ] Flash permanen (`fastboot flash boot`) — **hanya setelah semua uji RAM lolos & disetujui user**
