//! Isi semua subhalaman Settings (digambar `kadar/halaman.rs`), pencarian pengaturan, dan
//! baris kartu gaya lama yang masih dipakai Terminal, Memory, dan daftar app Android.
use std::time::Duration;

use mini_ui_kit::components::text_top;
use mini_ui_kit::{MiniIcon, ThemeMode};
use os_hal::radio::WifiNetwork;
use os_hal::service::HwCommand;

use super::kadar::formulir::{Formulir, Jenis, Kolom};
use super::kadar::halaman::{Baris, Halaman, Nilai, Tombol};
use super::modal::pilihan;
use super::state::{MiniAction, MiniAppId, SettingsPage};
use super::ui::Ui;
use super::MiniOs;
use crate::apps::settings::sinyal;

pub(super) enum Tail {
    None,
    Chevron,
}

pub(super) const ROW_H: i32 = 108;

/// Satu baris kartu. Mengembalikan posisi Y baris berikutnya.
#[allow(clippy::too_many_arguments)]
pub(super) fn row(ui: &mut Ui<'_>, x: i32, y: i32, w: i32, icon: Option<MiniIcon>, title: &str, sub: &str, tail: Tail, action: Option<MiniAction>) -> i32 {
    let t = ui.t;
    ui.card(x, y, w, ROW_H - 10);
    let mut tx = x + 24;
    if let Some(ic) = icon {
        ui.icon(ic, x + 48, y + 49, 40, t.accent);
        tx = x + 92;
    }
    let tail_w = match &tail {
        Tail::None => 20,
        Tail::Chevron => 56,
    };
    let max = x + w - tail_w - tx;
    if sub.is_empty() {
        ui.text_fit(tx, text_top(y + 49, 28), max, title, 28, t.fg);
    } else {
        ui.text_fit(tx, y + 15, max, title, 28, t.fg);
        ui.text_fit(tx, y + 58, max, sub, 24, t.fg_sec);
    }
    match tail {
        Tail::None => {}
        Tail::Chevron => ui.icon(MiniIcon::Right, x + w - 36, y + 49, 30, t.fg_ter),
    }
    if let Some(a) = action {
        ui.hit(x, y, w, ROW_H - 10, a);
    }
    y + ROW_H
}

/// Deretan pilihan; yang aktif diberi warna aksen.
pub(super) fn segmented(ui: &mut Ui<'_>, x: i32, y: i32, w: i32, items: &[(&str, bool, MiniAction)]) -> i32 {
    let gap = 12;
    let n = items.len().max(1) as i32;
    let bw = (w - gap * (n - 1)) / n;
    for (i, (label, on, action)) in items.iter().enumerate() {
        ui.button(x + i as i32 * (bw + gap), y, bw, 76, label, *on, *action);
    }
    y + 92
}

/// Pemakaian penyimpanan dari `df` (di-cache 10 detik agar tidak memblokir frame UI).
pub(super) fn read_storage() -> Vec<(String, String, i32)> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static CACHE: OnceLock<Mutex<(Instant, Vec<(String, String, i32)>)>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(60), Vec::new())));
    if let Ok(mut guard) = lock.lock() {
        if guard.0.elapsed() < Duration::from_secs(10) {
            return guard.1.clone();
        }
        let rows = read_storage_uncached();
        *guard = (Instant::now(), rows.clone());
        return rows;
    }
    read_storage_uncached()
}

fn read_storage_uncached() -> Vec<(String, String, i32)> {
    let Ok(out) = std::process::Command::new("df")// Userdata dulu (bila ter-mount), lalu partisi tempat pengaturan disimpan.
        .args(["-P", "-k", "/mnt/userdata", "/var/lib/minios", "/"]).output() else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let mut seen = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 6 || seen.contains(&f[0].to_string()) {
            continue;
        }
        let (Ok(total), Ok(used)) = (f[1].parse::<u64>(), f[2].parse::<u64>()) else { continue };
        if total == 0 {
            continue;
        }
        seen.push(f[0].to_string());
        let gb = |kb: u64| kb as f64 / (1024.0 * 1024.0);
        rows.push((f[5].to_string(), format!("{:.2} GB of {:.2} GB used", gb(used), gb(total)), (used * 100 / total) as i32));
    }
    rows
}

use MiniAction as A;
use SettingsPage as P;

/// Yang bisa dicari di Settings: (ikon, nama, tujuan, kata kunci). Sama dengan `SETS` di mockup.
pub(super) const DAFTAR: &[(MiniIcon, &str, MiniAction, &str)] = &[
    (MiniIcon::Sun, "Brightness", A::Settings(P::Display), "screen light kecerahan"),
    (MiniIcon::Moon, "Dark theme", A::Settings(P::Display), "light tema"),
    (MiniIcon::Sun, "Accent colour", A::Settings(P::Display), "warna"),
    (MiniIcon::Layers, "Upscaler (FSR / FastCAS)", A::Settings(P::Display), "fsr cas sharpen upscale fps game"),
    (MiniIcon::Volume, "Volume", A::Settings(P::Sound), "loud suara"),
    (MiniIcon::Volume, "Vibrate", A::Settings(P::Sound), "getar"),
    (MiniIcon::Volume, "Ringtone", A::Settings(P::Sound), "nada dering"),
    (MiniIcon::Clock, "Alarm sound", A::Settings(P::Sound), ""),
    (MiniIcon::Wifi, "Wi-Fi", A::Settings(P::Wifi), "network internet password jaringan"),
    (MiniIcon::Bluetooth, "Bluetooth", A::Settings(P::Bluetooth), "headphones speaker pair"),
    (MiniIcon::Bell, "Notifications", A::Settings(P::Notifications), "focus quiet hours"),
    (MiniIcon::Shield, "Lock and PIN", A::Settings(P::Security), "password security kunci"),
    (MiniIcon::Key, "Change PIN", A::Settings(P::Security), ""),
    (MiniIcon::Hand, "Gestures", A::Settings(P::Gestures), "back start home"),
    (MiniIcon::Clock, "Date and time", A::Settings(P::DateTime), "time zone jam 24-hour"),
    (MiniIcon::Android, "Android apps", A::Settings(P::Android), "dockdroid brave aurora"),
    (MiniIcon::Battery, "Battery", A::Settings(P::Battery), "charge power baterai"),
    (MiniIcon::Drive, "Storage", A::OpenApp(MiniAppId::Files), "space memory card"),
    (MiniIcon::Memory, "Memory", A::OpenApp(MiniAppId::SystemInfo), "ram"),
    (MiniIcon::Timer, "Screen time", A::Settings(P::Limits), "limit"),
    (MiniIcon::Memory, "Keep memory free", A::Settings(P::Saver), "saver"),
    (MiniIcon::Clipboard, "Clipboard", A::Settings(P::Clip), "copy paste"),
    (MiniIcon::Update, "System update", A::Settings(P::Update), "version upgrade"),
    (MiniIcon::CloudUpload, "Backup", A::Settings(P::Backup), "restore microsd"),
    (MiniIcon::Power, "Power", BUKA_DAYA, "restart off shutdown screenshot"),
    (MiniIcon::Cpu, "Hardware", A::Settings(P::Hardware), "diagnostics doors sensors wifi modem camera hardware"),
    (MiniIcon::Info, "About", A::Settings(P::About), "version"),
];

const BUKA_DAYA: MiniAction = A::Fungsi(|os, _| os.open_power_menu(), 0);

/// GB kosong dari teks `read_storage`: "{terpakai} GB of {total} GB used".
pub(super) fn bebas(teks: &str) -> Option<f64> {
    let mut angka = teks.split_whitespace().filter_map(|k| k.parse::<f64>().ok());
    let terpakai = angka.next()?;
    Some(angka.next()? - terpakai)
}

fn nama_perangkat() -> &'static str {
    os_hal::device::Device::get().name.as_str()
}

/// "0.1"
pub(super) fn versi() -> &'static str {
    env!("CARGO_PKG_VERSION").rsplit_once('.').map_or("", |v| v.0)
}

/// "UTC+7"
pub(super) fn zona(jam: i32) -> String {
    format!("UTC{}{}", if jam < 0 { '−' } else { '+' }, jam.abs())
}

impl MiniOs {
    pub(super) fn halaman_settings(&self) -> bool {
        self.active_app == Some(MiniAppId::Settings) && !self.settings_page.sendiri()
    }

    pub(super) fn memindai(&self) -> bool {
        self.settings_page == P::Wifi && self.content.scan_at.is_some_and(|at| at.elapsed() < Duration::from_millis(1400))
    }

    /// Saklar yang diingat di kv `opsi.<kunci>`.
    fn saklar_opsi(&self, kunci: &'static str, bawaan: u32, nama: &str, sub: &str) -> Baris {
        let on = self.opsi(kunci, bawaan) != 0;
        Baris::saklar(nama, sub, on, A::Opsi(kunci, u32::from(!on)))
    }

    pub(super) fn fsr_mode(&self) -> &str {
        match self.prefs.kv.get("fsr.mode").map(String::as_str) {
            Some("3tap") => "3tap",
            Some("ultra") => "ultra",
            _ => "off",
        }
    }

    pub(super) fn set_fsr_mode(&mut self, mode: &str) {
        let m = match mode {
            "3tap" => "3tap",
            "ultra" => "ultra",
            _ => "off",
        };
        self.prefs.kv.insert("fsr.mode".into(), m.into());
        let _ = std::fs::write("/run/gpuroot/mnt/fsr_mode", format!("{m}\n"));
        self.show_toast(match m {
            "3tap" => "FSR: FastCAS 3-tap",
            "ultra" => "FSR: FastCAS Ultra",
            _ => "FSR: Off",
        });
    }

    pub(super) fn fsr_sharp(&self) -> i32 {
        self.prefs.kv.get("fsr.sharp").and_then(|s| s.parse::<i32>().ok()).unwrap_or(70).clamp(0, 100)
    }

    pub(super) fn sync_fsr(&self) {
        let m = self.fsr_mode();
        let s = self.fsr_sharp();
        let _ = std::fs::write("/run/gpuroot/mnt/fsr_mode", format!("{m}\n"));
        let _ = std::fs::write("/run/gpuroot/mnt/fsr_sharp", format!("{s}\n"));
    }

    pub(super) fn set_fsr_sharp(&mut self, pct: i32) {
        let v = pct.clamp(0, 100);
        self.prefs.kv.insert("fsr.sharp".into(), v.to_string());
        let _ = std::fs::write("/run/gpuroot/mnt/fsr_sharp", format!("{v}\n"));
    }

    pub(super) fn render_scale(&self) -> u32 {
        self.prefs.kv.get("fsr.scale").and_then(|s| s.parse::<u32>().ok()).unwrap_or(100).clamp(50, 100)
    }

    pub(super) fn set_render_scale(&mut self, pct: u32) {
        let v = pct.clamp(50, 100);
        self.prefs.kv.insert("fsr.scale".into(), v.to_string());
        self.android.pending_render_scale = Some(v);
        self.show_toast(if v >= 100 { "Render scale: 100% Native".into() } else { format!("Render scale: {v}%") });
    }

    fn satu_opsi(&self, kunci: &'static str, nama: &[&str]) -> Vec<Baris> {
        let kini = self.opsi(kunci, 0);
        (0..).zip(nama).map(|(i, n)| Baris::satu(n, kini == i, A::Opsi(kunci, i))).collect()
    }

    pub(super) fn susun_halaman(&mut self) -> Halaman {
        let mut h = Halaman { judul: self.settings_page.title().into(), ..Default::default() };
        let b = &mut h.baris;
        match self.settings_page {
            P::Root | P::Battery | P::Limits | P::Saver | P::Clip | P::Backup | P::Update | P::Hardware | P::Gyro => {}
            P::Display => {
                h.sub = "Drag brightness, tap the rest".into();
                let terang = self.prefs.brightness;
                b.push(Baris::geser(MiniIcon::Sun, "Brightness", terang as f32 / 100.0, Nilai::Terang).ekor(format!("{terang}%")));
                b.push(Baris::saklar("Dark theme", "", self.prefs.ui.theme == ThemeMode::Dark, A::ToggleTheme));
                b.push(Baris::cap("Accent colour"));
                b.push(Baris::warna());
                b.push(Baris::cap("Screen turns off after"));
                for (nama, detik) in [("15 seconds", 15), ("30 seconds", 30), ("1 minute", 60), ("5 minutes", 300)] {
                    b.push(Baris::satu(nama, self.prefs.timeout_secs == detik, A::SetTimeout(detik)));
                }
                b.push(Baris::cap("Rotation"));
                b.push(self.saklar_opsi("rotasi", 1, "Lock rotation", ""));
                b.push(Baris::cap("Upscaler (FSR / FastCAS)"));
                let fm = self.fsr_mode();
                let fs = self.fsr_sharp();
                b.push(Baris::satu("Off (Zero-copy MDP5)", fm == "off", A::Fungsi(|os, _| os.set_fsr_mode("off"), 0)));
                b.push(Baris::satu("FastCAS 3-tap (Fast, 60 FPS)", fm == "3tap", A::Fungsi(|os, _| os.set_fsr_mode("3tap"), 1)));
                b.push(Baris::satu("FastCAS Ultra (5-tap, Balanced)", fm == "ultra", A::Fungsi(|os, _| os.set_fsr_mode("ultra"), 2)));
                b.push(Baris::geser(MiniIcon::Layers, "Sharpness", fs as f32 / 100.0, Nilai::FsrSharp).ekor(format!("{fs}%")));
                b.push(Baris::cap("Android render scale (boosts FPS)"));
                let rs = self.render_scale();
                for (label, pct) in [
                    ("100% Native (Reset)", 100u32),
                    ("77% Ultra Quality", 77),
                    ("67% Quality (Recommended)", 67),
                    ("59% Balanced", 59),
                    ("50% Performance", 50),
                ] {
                    b.push(Baris::satu(label, rs == pct, A::Fungsi(|os, p| os.set_render_scale(p), pct)));
                }
            }
            P::Sound => {
                h.sub = "Drag the volume".into();
                let suara = self.prefs.volume;
                b.push(Baris::geser(MiniIcon::Volume, "Volume", suara as f32 / 100.0, Nilai::Suara).ekor(format!("{suara}%")));
                b.push(self.saklar_opsi("getar", 1, "Vibrate", "For calls and alarms"));
                b.push(Baris::cap("Ringtone"));
                b.extend(self.satu_opsi("dering", &["Ombak", "Lonceng", "Bambu"]));
                b.push(Baris::cap("Alarm sound"));
                b.extend(self.satu_opsi("alarm", &["Gentle", "Rising", "Loud"]));
            }
            P::Notifications => {
                h.sub = "What is allowed to reach you".into();
                b.push(Baris::saklar("Focus", "Silences everything but alarms", self.focus, A::ToggleFocus));
                let (dari, sampai) = self.prefs.quiet.unwrap_or((22, 6));
                b.push(Baris::saklar("Quiet hours", &format!("{dari:02}:00 to {sampai:02}:00"), self.prefs.quiet.is_some(), A::ToggleQuiet));
                b.push(self.saklar_opsi("notif_kunci", 1, "Show on the lock screen", ""));
                b.push(Baris::cap("Apps"));
                b.push(self.saklar_opsi("notif_phone", 1, "Phone", ""));
                b.push(self.saklar_opsi("notif_messages", 1, "Messages", ""));
                b.push(self.saklar_opsi("notif_tasks", 1, "Tasks", ""));
                b.push(self.saklar_opsi("notif_android", 0, "Android apps", "From DockDroid"));
            }
            P::Security => {
                let pin = self.prefs.lock_pin.is_some();
                h.sub = if pin { "PIN is on" } else { "No PIN" }.into();
                b.push(Baris::saklar("Ask for a PIN", "", pin, if pin { A::PinRemove } else { A::PinSet }));
                b.push(Baris::polos(MiniIcon::Key, "Change PIN", A::PinSet).ekor("Six digits"));
                b.push(Baris::cap("Lock after"));
                b.extend(self.satu_opsi("kunci", &["Right away", "30 seconds", "5 minutes"]));
                b.push(Baris::cap("Now"));
                b.push(Baris::polos(MiniIcon::Lock, "Lock the phone", A::Lock));
            }
            P::Bluetooth => {
                h.sub = if self.bt { "On, visible as Mini OS" } else { "Off" }.into();
                b.push(Baris::saklar("Bluetooth", "", self.bt, A::ToggleBt));
                if self.bt {
                    b.push(Baris::cap("Devices"));
                    b.push(Baris::polos(MiniIcon::Search, "Pair a new device", A::Belum("Bluetooth pairing")));
                } else {
                    b.push(Baris::cap("Turn it on to see your devices."));
                }
            }
            P::Gestures => {
                h.sub = "There are no Back or Start buttons".into();
                for (ikon, nama, sub) in [
                    (MiniIcon::Back, "Back", "Drag in from the left or right edge"),
                    (MiniIcon::Home, "Start", "Swipe the pill up"),
                    (MiniIcon::AppsSwitcher, "Open apps", "Hold the pill"),
                    (MiniIcon::Down, "Quick panel", "Drag down from the top"),
                    (MiniIcon::Search, "Search", "Swipe the pill right, or pull Start down"),
                    (MiniIcon::Hand, "One hand", "Swipe the pill down"),
                ] {
                    b.push(Baris::polos(ikon, nama, A::Diam).sub(sub));
                }
            }
            P::DateTime => {
                let (jam24, tz) = (self.prefs.clock_24h, self.prefs.tz_hours);
                h.sub = format!("{}-hour, {}", if jam24 { 24 } else { 12 }, zona(tz));
                b.push(self.saklar_opsi("jam_jaringan", 1, "Set from the network", ""));
                b.push(Baris::cap("Clock"));
                for (nama, ini) in [("24-hour, 17:24", true), ("12-hour, 5:24 pm", false)] {
                    b.push(Baris::satu(nama, jam24 == ini, if jam24 == ini { A::Diam } else { A::ToggleClock24 }));
                }
                b.push(Baris::cap("Time zone, drag to change"));
                b.push(Baris::geser(MiniIcon::Globe, zona(tz), (tz + 12) as f32 / 26.0, Nilai::Zona));
            }
            P::Android => {
                let on = self.android.running;
                h.sub = if on { "DockDroid is running" } else { "DockDroid is stopped" }.into();
                b.push(Baris::saklar("DockDroid", "Uses about 600 MB while it runs", on, A::AndroidToggle));
                if on {
                    b.push(Baris::cap("Apps"));
                    for (i, app) in self.android.apps.iter().enumerate() {
                        b.push(Baris::polos(super::apps::ikon_android(&app.package), app.name.clone(), A::AndroidLaunch(i)));
                    }
                } else {
                    b.push(Baris::cap("Android apps are closed until you turn it on."));
                }
            }
            P::About => {
                if self.storage_info.is_empty() {
                    self.storage_info = read_storage();
                }
                h.sub = format!("Mini OS {} on Alpine Linux", versi());
                let kosong = self.storage_info.first().and_then(|s| bebas(&s.1)).map_or("Unavailable".into(), |gb| format!("{gb:.1} GB free"));
                b.push(Baris::polos(MiniIcon::Phone, "Phone", A::Diam).ekor(nama_perangkat()));
                b.push(Baris::polos(MiniIcon::Cpu, "Android apps", A::Diam).ekor("DockDroid"));
                b.push(Baris::polos(MiniIcon::Storage, "Storage", A::Diam).ekor(kosong));
                b.push(Baris::cap("Care"));
                b.push(Baris::polos(MiniIcon::Update, "System update", A::Settings(P::Update)));
                b.push(Baris::polos(MiniIcon::CloudUpload, "Backup", A::Settings(P::Backup)).ekor("To microSD"));
                b.push(Baris::polos(MiniIcon::Power, "Power", BUKA_DAYA).sub("Off, restart, screenshot"));
                b.push(Baris::cap("Start over"));
                b.push(Baris::polos(MiniIcon::Restart, "Run first setup again", A::Fungsi(|os, _| os.tanya_setup(), 0)));
            }
            P::Wifi => {
                h.sub = if self.memindai() {
                    "Scanning…"
                } else if self.wifi {
                    "The fuller the bar, the closer the network"
                } else {
                    "Off"
                }
                .into();
                b.push(Baris::saklar("Wi-Fi", "", self.wifi, A::ToggleWifi));
                let ini = self.hw.wifi_connected_ssid.as_deref();
                for (i, n) in self.hw.wifi_networks.iter().enumerate().filter(|_| self.wifi) {
                    let (kuat, sambung) = (sinyal(n.signal_dbm), ini == Some(n.ssid.as_str()));
                    let baris = Baris::lacak(n.ssid.clone(), kuat as f32 / 100.0, A::WifiPick(i));
                    b.push(if sambung {
                        baris.ikon(MiniIcon::Wifi).ekor("Connected")
                    } else {
                        baris.ikon(if n.secured { MiniIcon::WifiLock } else { MiniIcon::Wifi }).ekor(format!("{kuat}%")).pudar()
                    });
                }
                let nama = if self.memindai() { "Scanning…" } else { "Scan again" };
                h.dek.push(Tombol { ikon: MiniIcon::Refresh, nama: nama.into(), utama: false, tindakan: A::WifiScan });
            }
            P::Find => {
                h.sub = "Type what you want to change".into();
                h.cari = Some("Search settings");
                let q = self.cmd_query.trim().to_lowercase();
                b.extend(
                    DAFTAR
                        .iter()
                        .filter(|d| format!("{} {}", d.1, d.3).to_lowercase().contains(&q))
                        .map(|&(ikon, nama, aksi, _)| Baris::polos(ikon, nama, aksi)),
                );
                if b.is_empty() {
                    b.push(Baris::cap("No setting has that name."));
                }
            }
        }
        h
    }

    fn tanya_setup(&mut self) {
        let mulai = A::Fungsi(|os, _| os.mulai_setup(), 0);
        self.tanya("Run setup again?", "Your files stay. Clock, colour, Wi-Fi and PIN are asked again.", vec![pilihan(MiniIcon::Right, "Start setup", mulai)]);
    }

    /// Jaringan yang sedang tersambung diketuk.
    pub(super) fn lembar_wifi(&mut self, n: &WifiNetwork) {
        let items = vec![pilihan(MiniIcon::WifiOff, "Forget this network", A::WifiForget)];
        self.tanya(n.ssid.clone(), format!("Connected, {}% signal", sinyal(n.signal_dbm)), items);
    }

    pub(super) fn minta_sandi_wifi(&mut self, ssid: String) {
        let gagal = self.hw.wifi_failed.as_ref() == Some(&ssid);
        let kolom = vec![Kolom { label: "Password", jenis: Jenis::Sandi, ..Default::default() }];
        self.isi_formulir(Formulir {
            sub: if gagal { "Wrong password, or the network is out of range" } else { "This network needs a password" }.into(),
            selesai: "Connect",
            // WPA2-PSK menolak kata sandi di bawah 8 karakter
            minimal: 8,
            ..Formulir::baru(ssid, kolom, |os, mut f| {
                os.hw.wifi_status_msg = format!("Connecting to {}...", f.judul);
                os.send_hw(HwCommand::ConnectWifi { ssid: f.judul, password: f.kolom.remove(0).isi });
            })
        });
    }

    #[cfg(test)]
    pub(super) fn potret_halaman(&mut self, nama: &str) {
        self.active_app = Some(MiniAppId::Settings);
        self.settings_page = match nama {
            "sound" => P::Sound,
            "notif" => P::Notifications,
            "lock" => P::Security,
            "bt" => P::Bluetooth,
            "gestures" => P::Gestures,
            "date" => P::DateTime,
            "android" => P::Android,
            "about" => P::About,
            "wifi" => P::Wifi,
            "find" => P::Find,
            "limits" => P::Limits,
            "saver" => P::Saver,
            "clip" => P::Clip,
            "backup" => P::Backup,
            "update" => P::Update,
            "battery" => P::Battery,
            _ => P::Display,
        };
        self.prefs.brightness = 70;
        self.prefs.volume = 55;
        self.prefs.timeout_secs = 30;
        self.prefs.quiet = Some((22, 6));
        self.prefs.lock_pin = Some(super::pin::PinHash::new("123456"));
        self.wifi = true;
        self.bt = false;
        self.android.running = true;
        self.android.apps = [("Brave", "com.brave.browser"), ("Aurora Store", "com.aurora.store")]
            .map(|(n, p)| crate::android::AndroidApp { name: n.into(), package: p.into(), icon: None })
            .into();
        self.storage_info = vec![("/".into(), "11.90 GB of 18.00 GB used".into(), 34)];
        self.debug_hardware(|hw| {
            hw.wifi_connected_ssid = Some("Rumah".into());
            hw.wifi_networks = [("Rumah", -37), ("Rumah 5G", -47), ("Warkop Sebelah", -62), ("IndoTetangga", -70), ("Printer kantor", -81)]
                .map(|(s, d)| WifiNetwork { ssid: s.into(), signal_dbm: d, secured: true })
                .into();
            hw.backlight = Some(os_hal::power::BacklightInfo { name: "uji".into(), path: Default::default(), current: 70, max: 100 });
        });
    }
}
