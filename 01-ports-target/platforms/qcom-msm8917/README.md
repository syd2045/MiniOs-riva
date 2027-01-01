# Platform Qualcomm MSM8917 (`qcom-msm8917`)

> Chipset **Snapdragon 425 / MSM8917**: quad-core Cortex-A53 1,4 GHz (satu cluster,
> tanpa big.LITTLE), GPU Adreno 308, display MDSS MDP5, sound control via WCNSS
> Pronto (Wi-Fi/BT), PMIC PM8937. Dipakai antara lain Xiaomi Redmi 5A (`riva`),
> Redmi 4A (`rolex`), dan Redmi Go (`tiare`).

## Kernel yang dipakai

- **Basis:** Linux **4.9.262** (CAF/LineageOS unified `rova`), defconfig
  `rova_defconfig` — sudah aktif dari pabrik: `CONFIG_FB_MSM_MDSS` (MDP5 vendor),
  `CONFIG_QCOM_KGSL`, `CONFIG_PRONTO_WLAN`/`WCNSS_CORE_PRONTO`,
  `CONFIG_ANDROID_BINDER_IPC`, `CONFIG_CGROUP_FREEZER`, `CONFIG_OVERLAY_FS`,
  `CONFIG_USB_CONFIGFS_RNDIS`, `CONFIG_ZRAM`, driver sentuh Goodix GT9xx + FocalTech FT5346.
  Sumber & SHA pin ada di `kernel/SUMBER.txt`.
- **Fragment Mini OS:** `kernel/minios.fragment` ditambahkan di atas defconfig
  (UTS/PID/IPC/NET namespace, SYSVIPC, VETH, binderfs, RD_LZ4).
- **Kernel stock MIUI 3.18 tidak dipakai** sebagai basis utama: terlalu tua untuk
  kontrak container DockDroid (binderfs & freezer modern tidak terjamin), dan
  branch resmi Xiaomi `riva-o-oss` hanya disimpan sebagai referensi cadangan.

## Gap yang diketahui (jujur, belum terverifikasi di hardware)

- **EROFS tidak tersedia di kernel 4.9** — fragment memintanya, `olddefconfig` akan
  membuangnya. Image generik DockDroid saat ini ext4, jadi bukan penghalang boot.
- **Binderfs TIDAK ada di tree ini** (terverifikasi: `drivers/android/Kconfig`
  versi lineage-18.1 4.9.262 tidak punya `ANDROID_BINDERFS`). Yang dipakai:
  isolasi multi-node binder (`CONFIG_ANDROID_BINDER_DEVICES` 6 node) seperti
  pola `begonia` — sudah terbukti bisa dengan DockDroid.
- **Pipe MDP5** (`ui_pipe`/`app_pipe` di `device.toml`): indeks pipe snapshot
  MSM8917 berbeda dari MSM8937 — wajib dibaca dari `mdss_mdp.c` vendor / uji live.
- **`CONFIG_MODULE_SIG_FORCE=y` di defconfig**: modul `.ko` kustom tidak akan
  termuat; semua driver Mini OS harus built-in (`=y`).
- Toolchain: kernel 4.9 era CAF dibangun dengan gcc lama; clang/lld sangat baru
  kemungkinan besar gagal. Lihat catatan di `kernel/build.sh`.

## Status

Scaffolding platform selesai; **build kernel pertama dan uji boot di HP fisik
`riva` masih menunggu** (lihat checklist di `../../devices/xiaomi-riva/CHECKLIST.md`).
