# `scripts/` — Skrip Khusus Perangkat Ini

Taruh di sini **hanya** skrip yang spesifik untuk satu model HP ini (misalnya `build-<hp>-boot.ps1`, `test-fastboot-boot.ps1`, `push-gpu-overlay.py`, `extract_vendor_blobs.py`).

Skrip **umum** yang dipakai banyak HP (`bootimg_tool.py`, `convert_erofs_wsl.sh`, `install_dockdroid_images.sh`, `build_rootfs_wsl.sh`, `strip_dockdroid_system_wsl.sh`, `shrink_rootfs_wsl.sh`, `repack_rootfs_wsl.sh`) harus tetap berada di `../../tools/` (jangan diduplikasi!).

Untuk `xiaomi-riva` tersedia skrip khusus Linux/WSL (padanan `build-device.ps1`):

```bash
bash scripts/build-xiaomi-riva-boot.sh              # device.toml wajib bebas TODO
bash scripts/build-xiaomi-riva-boot.sh --allow-todo # artefak uji UNVERIFIED (jangan flash)
```

Di Windows tetap bisa memakai skrip generik repo:

```powershell
04-mini-os\tools\validate-device.ps1 -Device xiaomi-riva -Platform qcom-msm8917
04-mini-os\tools\build-device.ps1 -Device xiaomi-riva -Platform qcom-msm8917
```
