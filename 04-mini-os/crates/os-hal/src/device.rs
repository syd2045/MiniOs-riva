//! Profil perangkat (`device/<hp>/device.toml`, dipasang sebagai `/etc/device.toml`).
//! Semua yang khas satu HP ada di sana; kode tidak menulisnya mati.
//!
//! Hanya bentuk `kunci = nilai` yang dipakai (nilai teks boleh diapit kutip,
//! daftar dipisah spasi).

use std::sync::OnceLock;

pub const PATH: &str = "/etc/device.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// Lebar kanvas UI; tingginya mengikuti rasio panel.
    pub ui_width: u32,
    /// Akhiran pustaka driver: `libEGL_<egl>.so`.
    pub egl: String,
    /// Node `/dev` yang dibutuhkan driver GPU.
    pub gpu_nodes: String,
    /// Properti tambahan untuk driver (`nama=nilai`, dipisah spasi).
    pub gpu_props: String,
    pub ui_pipe: u32,
    pub app_pipe: u32,
    pub userdata: Vec<String>,
    pub sdcard: Vec<String>,
    /// Isi `/proc/device-tree/compatible` yang menandai HP ini.
    pub compatible: Vec<String>,
    /// Folder sysfs pengatur GPU (devfreq, min_pwrlevel); kosong = tidak diatur.
    pub gpu_sysfs: String,
    /// Governor GPU saat santai, dicoba berurutan.
    pub gpu_governors: Vec<String>,
    /// Penyimpanan yang disetel baca-duluannya (`mmcblk0`).
    pub storage: Vec<String>,
    /// Core untuk app Android, format cpuset.
    pub app_cores: String,
    /// Batas RAM Android dalam MB; 0 = tanpa batas.
    pub android_ram_cap_mb: u32,
    pub zram_mb: u64,
    /// Partisi firmware: `sumber,tujuan,jenis`.
    pub firmware: Vec<String>,
    /// Node `/dev` dari `/sys/class/<entri>/dev`, untuk kernel tanpa devtmpfs.
    pub sys_nodes: Vec<String>,
    /// Backend inisialisasi Wi-Fi (`"wcnss"` untuk Qualcomm Pronto, `"generic"`, atau `"none"`).
    pub wifi_driver: String,
    /// Backend compositor (`"mdp"` untuk Qualcomm MDP5, `"hwc"` untuk generik DRM/HWC2).
    pub display_backend: String,
    /// Daftar kemampuan aktif bertahap (`display touch wifi dockdroid audio sensor modem`).
    pub features: Vec<String>,
    /// Override kerapatan piksel Android (0 = hitung otomatis dari lebar panel target sw360dp).
    pub lcd_density: u32,
    /// Fallback MAC unicast Wi-Fi untuk driver tertentu (mis. `wcnss`), format `xx:xx:xx:xx:xx:xx`.
    pub wifi_mac_fallback: String,
    /// Daftar node `/dev/<nama>` subsystem (mis. `subsys_adsp`) yang dibuka & ditahan hidup saat boot.
    pub subsys_boot: Vec<String>,
    /// Backend HAL audio Android di DockDroid (kosong atau `"default"` = default generik).
    pub audio_hal: String,
    /// Driver modem generik (`"qcom-qmi"`, `"mtk-ccci"`, `"mbim"`, `"none"`, atau kosong).
    pub modem_driver: String,
    /// Driver Bluetooth generik (`"wcnss"`, `"hci-uart"`, `"generic"`, `"none"`, atau kosong).
    pub bt_driver: String,
    /// Backend kamera (`"v4l2"`, `"hal3"`, `"none"`, atau kosong).
    pub camera_backend: String,
    /// Pemetaan sumbu accelerometer ke layar (`"portrait"`, `"rot90"`, `"rot180"`, `"rot270"`).
    pub sensor_axis: String,
    pub usb_serial: String,
}

impl Default for Device {
    fn default() -> Self {
        Self {
            name: "generik".into(),
            ui_width: 720,
            egl: String::new(),
            gpu_nodes: "fb0".into(),
            gpu_props: String::new(),
            ui_pipe: 16,
            app_pipe: 1,
            userdata: vec!["/dev/block/by-name/userdata".into()],
            sdcard: Vec::new(),
            compatible: Vec::new(),
            gpu_sysfs: String::new(),
            gpu_governors: vec!["simple_ondemand".into()],
            storage: vec!["mmcblk0".into()],
            app_cores: String::new(),
            android_ram_cap_mb: 0,
            zram_mb: 1024,
            firmware: Vec::new(),
            sys_nodes: Vec::new(),
            wifi_driver: "generic".into(),
            display_backend: "mdp".into(),
            features: Vec::new(),
            lcd_density: 0,
            wifi_mac_fallback: String::new(),
            subsys_boot: Vec::new(),
            audio_hal: String::new(),
            modem_driver: String::new(),
            bt_driver: String::new(),
            camera_backend: String::new(),
            sensor_axis: "portrait".into(),
            usb_serial: "minios".into(),
        }
    }
}

impl Device {
    /// Satu pintu pembacaan profil perangkat (di-cache sekali via `OnceLock`).
    pub fn get() -> &'static Self {
        static DEVICE: OnceLock<Device> = OnceLock::new();
        DEVICE.get_or_init(Self::load)
    }

    pub fn load() -> Self {
        std::fs::read_to_string(PATH).map(|s| Self::parse(&s)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut d = Self::default();
        for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim().trim_matches('"');
            let list = || value.split_whitespace().map(String::from).collect();
            match key.trim() {
                "name" => d.name = value.into(),
                "ui_width" => d.ui_width = value.parse().unwrap_or(d.ui_width),
                "egl" => d.egl = value.into(),
                "gpu_nodes" => d.gpu_nodes = value.into(),
                "gpu_props" => d.gpu_props = value.into(),
                "ui_pipe" => d.ui_pipe = value.parse().unwrap_or(d.ui_pipe),
                "app_pipe" => d.app_pipe = value.parse().unwrap_or(d.app_pipe),
                "userdata" => d.userdata = list(),
                "sdcard" => d.sdcard = list(),
                "compatible" => d.compatible = list(),
                "gpu_sysfs" => d.gpu_sysfs = value.into(),
                "gpu_governors" => d.gpu_governors = list(),
                "storage" => d.storage = list(),
                "app_cores" => d.app_cores = value.into(),
                "android_ram_cap_mb" => d.android_ram_cap_mb = value.parse().unwrap_or(d.android_ram_cap_mb),
                "zram_mb" => d.zram_mb = value.parse().unwrap_or(d.zram_mb),
                "firmware" => d.firmware = list(),
                "sys_nodes" => d.sys_nodes = list(),
                "wifi_driver" => d.wifi_driver = value.into(),
                "display_backend" => d.display_backend = value.into(),
                "features" => d.features = list(),
                "lcd_density" => d.lcd_density = value.parse().unwrap_or(d.lcd_density),
                "wifi_mac_fallback" => d.wifi_mac_fallback = value.into(),
                "subsys_boot" => d.subsys_boot = list(),
                "audio_hal" => d.audio_hal = value.into(),
                "modem_driver" => d.modem_driver = value.into(),
                "bt_driver" => d.bt_driver = value.into(),
                "camera_backend" => d.camera_backend = value.into(),
                "sensor_axis" => d.sensor_axis = value.into(),
                "usb_serial" => d.usb_serial = value.into(),
                _ => {}
            }
        }
        d
    }

    /// Apakah `compatible` dari device tree ini milik HP yang diprofilkan.
    pub fn matches(&self, device_tree: &str) -> bool {
        self.compatible.iter().any(|c| device_tree.contains(c.as_str()))
    }

    /// Apakah fitur tertentu diaktifkan dalam profil perangkat.
    /// Jika `features` kosong (profil lama), seluruh fitur dianggap aktif agar kompatibel mundur.
    pub fn has_feature(&self, name: &str) -> bool {
        self.features.is_empty() || self.features.iter().any(|f| f.eq_ignore_ascii_case(name))
    }

    /// Validasi konfigurasi `device.toml` sebelum dipakai boot/porting.
    /// Mengembalikan daftar pesan kesalahan/peringatan (kosong = valid).
    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        if self.ui_width == 0 {
            issues.push("ui_width harus > 0".into());
        }
        if !matches!(self.display_backend.as_str(), "mdp" | "hwc") {
            issues.push(format!(
                "display_backend '{}' tidak dikenal (harus mdp|hwc)",
                self.display_backend
            ));
        }
        if !matches!(self.wifi_driver.as_str(), "wcnss" | "generic" | "none") {
            issues.push(format!(
                "wifi_driver '{}' tidak dikenal (harus wcnss|generic|none)",
                self.wifi_driver
            ));
        }
        if (1..1024).contains(&self.android_ram_cap_mb) {
            issues.push(format!(
                "android_ram_cap_mb {} terlalu kecil (0 = tanpa batas, atau minimal 1024)",
                self.android_ram_cap_mb
            ));
        }
        if !self.compatible.is_empty() && self.userdata.is_empty() {
            issues.push("userdata tidak boleh kosong untuk profil perangkat fisik".into());
        }
        if !self.wifi_mac_fallback.is_empty()
            && crate::radio::drivers::parse_mac_bytes(&self.wifi_mac_fallback).is_none()
        {
            issues.push(format!(
                "wifi_mac_fallback '{}' bukan format MAC xx:xx:xx:xx:xx:xx",
                self.wifi_mac_fallback
            ));
        }
        if !self.modem_driver.is_empty()
            && !matches!(self.modem_driver.as_str(), "qcom-qmi" | "mtk-ccci" | "mbim" | "none")
        {
            issues.push(format!(
                "modem_driver '{}' tidak dikenal (harus qcom-qmi|mtk-ccci|mbim|none)",
                self.modem_driver
            ));
        }
        if !self.bt_driver.is_empty()
            && !matches!(self.bt_driver.as_str(), "wcnss" | "hci-uart" | "generic" | "none")
        {
            issues.push(format!(
                "bt_driver '{}' tidak dikenal (harus wcnss|hci-uart|generic|none)",
                self.bt_driver
            ));
        }
        if !self.camera_backend.is_empty()
            && !matches!(self.camera_backend.as_str(), "v4l2" | "hal3" | "none")
        {
            issues.push(format!(
                "camera_backend '{}' tidak dikenal (harus v4l2|hal3|none)",
                self.camera_backend
            ));
        }
        if !self.sensor_axis.is_empty()
            && !matches!(self.sensor_axis.as_str(), "portrait" | "rot90" | "rot180" | "rot270")
        {
            issues.push(format!(
                "sensor_axis '{}' tidak dikenal (harus portrait|rot90|rot180|rot270)",
                self.sensor_axis
            ));
        }
        issues
    }

    /// Petakan percepatan `(ax, ay)` (m/s²) ke koordinat layar ter-normalisasi `(-1.0..=1.0)`
    /// sesuai orientasi pemasangan sensor pada `device.toml` (`sensor_axis`).
    pub fn map_accel_dot(&self, ax: f32, ay: f32) -> (f32, f32) {
        let (rx, ry) = match self.sensor_axis.as_str() {
            "rot90" => (-ay, ax),
            "rot180" => (ax, -ay),
            "rot270" => (ay, -ax),
            _ => (-ax, ay), // "portrait" (default Android modern)
        };
        ((rx / 9.81).clamp(-1.0, 1.0), (ry / 9.81).clamp(-1.0, 1.0))
    }

    /// Hitung DPI Android agar tampilan HP selalu proporsional (`sw360dp`),
    /// kecuali `lcd_density` diisi manual di `device.toml`.
    pub fn resolved_lcd_density(&self, panel_w: u32) -> u32 {
        if self.lcd_density > 0 {
            return self.lcd_density;
        }
        let w = if panel_w >= 240 {
            panel_w
        } else if self.ui_width >= 240 {
            self.ui_width
        } else {
            720
        };
        (w * 160 + 180) / 360
    }

    /// Kanvas UI untuk panel `w` x `h`; compositor membesarkannya ke panel.
    /// Rasio panel dipertahankan dan kanvas tidak pernah lebih kecil dari layar desain
    /// (`ui_width` x 16/9): tidak ada yang terpotong, elemen sebesar mungkin, dan ruang
    /// lebihnya diisi oleh tata letak. Layar mendatar diukur dari sisi pendeknya saja.
    pub fn canvas(&self, w: u32, h: u32) -> (u32, u32) {
        let (w, h) = (u64::from(w.max(1)), u64::from(h.max(1)));
        let lebar = if self.ui_width == 0 { w.min(h) } else { u64::from(self.ui_width) };
        let tinggi = lebar * 16 / 9;
        let (atas, bawah) = if w > h {
            (lebar, h)
        } else if lebar * h >= tinggi * w {
            (lebar, w)
        } else {
            (tinggi, h)
        };
        ((w * atas / bawah) as u32, (h * atas / bawah) as u32)
    }
}

/// Ukuran panel asli `(width, height)`: baca dari `/sys/class/graphics/fb0` bila ada,
/// lalu fallback ke DRM `/sys/class/drm/card*-*/modes`.
pub fn panel_size() -> Option<(u32, u32)> {
    if let Ok(modes) = std::fs::read_to_string("/sys/class/graphics/fb0/modes") {
        if let Some(sz) = parse_mode_line(&modes) {
            return Some(sz);
        }
    }
    if let Ok(vs) = std::fs::read_to_string("/sys/class/graphics/fb0/virtual_size") {
        if let Some(sz) = parse_fb_virtual_size(&vs) {
            return Some(sz);
        }
    }
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        for e in entries.flatten() {
            let modes_path = e.path().join("modes");
            if let Ok(modes) = std::fs::read_to_string(modes_path) {
                if let Some(sz) = parse_mode_line(&modes) {
                    return Some(sz);
                }
            }
        }
    }
    None
}

pub fn parse_mode_line(s: &str) -> Option<(u32, u32)> {
    for line in s.lines() {
        let rest = line.split(':').nth(1).unwrap_or(line).trim();
        let res = rest.split('p').next()?.split('i').next()?;
        let (ws, hs) = res.split_once('x')?;
        let w: u32 = ws.trim().parse().ok()?;
        let h: u32 = hs.trim().parse().ok()?;
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

pub fn parse_fb_virtual_size(s: &str) -> Option<(u32, u32)> {
    let (ws, hs) = s.trim().split_once(',')?;
    let w: u32 = ws.trim().parse().ok()?;
    let h: u32 = hs.trim().parse().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    // `fb0/virtual_size` sering 2x tinggi asli (double buffer, mis. 720x2560 -> 720x1280).
    let eff_h = if h >= w * 3 && h % 2 == 0 { h / 2 } else { h.min(w * 2) };
    Some((w, eff_h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_profile_and_scales_canvas() {
        let d = Device::parse("# x\nname = \"HP\"\nui_width=720\nuserdata = \"/a /b\"\napp_pipe = 3\n");
        assert_eq!((d.name.as_str(), d.app_pipe, d.userdata.len()), ("HP", 3, 2));
        assert_eq!(d.canvas(720, 1280), (720, 1280));
        assert_eq!(d.canvas(1080, 2400), (720, 1600));
        assert_eq!(d.canvas(480, 854), (720, 1281));
        // lebih lebar dari 16:9: tinggi desain yang jadi batas, lebarnya bertambah
        assert_eq!(d.canvas(1200, 1920), (800, 1280));
        assert_eq!(d.canvas(1536, 2048), (960, 1280));
        assert_eq!(d.canvas(1280, 720), (1280, 720));
    }

    #[test]
    fn repository_profiles_are_complete() {
        let d = Device::parse(include_str!("../../../../01-ports-target/devices/mi8937/device.toml"));
        assert!(d.name.contains("Redmi") && !d.userdata.is_empty() && !d.gpu_props.is_empty());
        assert!(d.matches("xiaomi,land\0qcom,msm8937\0"));
        assert_eq!((d.android_ram_cap_mb, d.zram_mb, d.firmware.len(), d.sys_nodes.len()), (0, 1536, 3, 7));
        assert_eq!(d.subsys_boot, vec!["subsys_adsp"]);
        assert_eq!(d.wifi_driver, "wcnss");
        assert_eq!(d.audio_hal, "msm8937");
        assert_eq!(d.camera_backend, "v4l2");
        assert_eq!(d.sensor_axis, "rot90");
        assert!(d.has_feature("wifi"));
        assert!(d.validate().is_empty(), "mi8937 validate errors: {:?}", d.validate());
        let scoped = Device::parse("features = \"display touch wifi\"");
        assert!(scoped.has_feature("wifi") && !scoped.has_feature("modem"));
    }

    #[test]
    fn repository_riva_profile_is_recognized() {
        // Hanya nilai terverifikasi-publik yang dikunci di sini (compatible
        // mainline msm8917-xiaomi-riva.dts, panel 720x1280, Adreno 308 MDP5/WCNSS
        // dari rova_defconfig 4.9.262). Nilai TODO di device.toml (partisi GPT,
        // pipe MDP5, firmware, sys_nodes) digembok oleh build-device.ps1 sampai
        // dibaca dari HP fisik — test ini sengaja tidak bergantung padanya.
        let d = Device::parse(include_str!("../../../../01-ports-target/devices/xiaomi-riva/device.toml"));
        assert!(d.name.contains("Redmi 5A"));
        assert!(d.matches("xiaomi,riva\0qcom,msm8917\0"));
        assert_eq!((d.ui_width, d.egl.as_str(), d.display_backend.as_str()), (720, "adreno", "mdp"));
        assert_eq!(d.wifi_driver, "wcnss");
        assert_eq!(d.bt_driver, "wcnss");
        assert!(!d.compatible.is_empty());
        assert!(d.validate().is_empty(), "xiaomi-riva validate errors: {:?}", d.validate());
    }

    #[test]
    fn maps_accel_dot_axes() {
        let p = Device::parse("sensor_axis = \"portrait\"");
        assert_eq!(p.map_accel_dot(9.81, -9.81), (-1.0, -1.0));
        let r90 = Device::parse("sensor_axis = \"rot90\"");
        assert_eq!(r90.map_accel_dot(9.81, -9.81), (1.0, 1.0));
        let bad = Device::parse("sensor_axis = \"diagonal\"");
        assert!(bad.validate().iter().any(|e| e.contains("sensor_axis")));
    }

    #[test]
    fn validates_profile_and_computes_lcd_density() {
        let bad = Device::parse(
            "ui_width = 0\ndisplay_backend = \"xyz\"\nwifi_driver = \"foo\"\nandroid_ram_cap_mb = 500\ncompatible = \"a,b\"\nuserdata = \"\"\nwifi_mac_fallback = \"bad-mac\"\nmodem_driver = \"bad\"\nbt_driver = \"bad\"\ncamera_backend = \"bad\"\n",
        );
        let issues = bad.validate();
        assert_eq!(issues.len(), 9, "issues: {issues:?}");

        let auto = Device::parse("ui_width = 720\n");
        assert_eq!(auto.resolved_lcd_density(720), 320);
        assert_eq!(auto.resolved_lcd_density(1080), 480);
        assert_eq!(auto.resolved_lcd_density(0), 320);

        let manual = Device::parse("ui_width = 1080\nlcd_density = 420\n");
        assert_eq!(manual.resolved_lcd_density(1080), 420);
    }

    #[test]
    fn parses_panel_modes_and_virtual_size() {
        assert_eq!(parse_mode_line("U:720x1280p-60\n"), Some((720, 1280)));
        assert_eq!(parse_mode_line("1080x2400\n"), Some((1080, 2400)));
        assert_eq!(parse_mode_line(""), None);
        assert_eq!(parse_fb_virtual_size("720,2560\n"), Some((720, 1280)));
        assert_eq!(parse_fb_virtual_size("1080,2400\n"), Some((1080, 2160)));
    }
}
