//! Layanan background non-blocking yang menyambungkan hardware smartphone ke OS UI
//! secara otomatis (auto-discovery + polling periodik + antrean perintah async).

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::audio::{self, AudioState};
use crate::camera::{self, CameraDevice};
use crate::led;
use crate::power::{self, BacklightInfo, BatteryStatus};
use crate::probe::{DeviceProfile, HwInventory};
use crate::radio::{self, RadioStatus, WifiNetwork};
use crate::sensor::{self, Orientation, SensorSnapshot};

#[derive(Debug, Clone)]
pub struct HardwareSnapshot {
    pub profile: DeviceProfile,
    pub is_real_hardware: bool,
    pub battery: Option<BatteryStatus>,
    pub backlight: Option<BacklightInfo>,
    pub radio: RadioStatus,
    pub wifi_ssids: Vec<String>,
    pub wifi_networks: Vec<WifiNetwork>,
    pub wifi_connected_ssid: Option<String>,
    pub wifi_ip: Option<String>,
    pub saved_wifi: Vec<String>,
    /// SSID yang sedang disambung atas permintaan pengguna.
    pub wifi_connecting: Option<String>,
    /// SSID yang gagal pada percobaan terakhir; tetap ada walau jaringan lama tersambung lagi.
    pub wifi_failed: Option<String>,
    /// `None` selama interface Wi-Fi belum muncul.
    pub wifi_enabled: Option<bool>,
    pub wifi_status_msg: String,
    pub sensors: SensorSnapshot,
    pub orientation: Orientation,
    pub audio: AudioState,
    pub cameras: Vec<CameraDevice>,
    pub has_flashlight: bool,
    pub flashlight_on: bool,
    pub volume_pct: u8,
    pub muted: bool,
    pub hw_report: String,
    pub revision: u64,
}

impl HardwareSnapshot {
    pub fn initial() -> Self {
        let inv = HwInventory::scan();
        let battery = power::read_battery();
        let backlight = power::detect_backlight();
        let radio = radio::probe_radio();
        let sensors = sensor::read_sensors();
        let orientation = sensors
            .accel
            .map(sensor::orientation_from_accel)
            .unwrap_or(Orientation::Portrait);
        let audio = audio::probe_audio();
        let cameras = camera::list_cameras();
        let has_flashlight = led::detect_flashlight().is_some();
        let is_real_hardware = battery.is_some()
            || backlight.is_some()
            || radio.has_wifi()
            || radio.has_modem()
            || !cameras.is_empty()
            || has_flashlight;

        Self {
            profile: inv.profile.clone(),
            is_real_hardware,
            battery,
            backlight,
            radio,
            wifi_ssids: Vec::new(),
            wifi_networks: Vec::new(),
            wifi_connected_ssid: None,
            wifi_ip: None,
            saved_wifi: Vec::new(),
            wifi_connecting: None,
            wifi_failed: None,
            wifi_enabled: None,
            wifi_status_msg: "Tap Scan to search Wi-Fi".to_string(),
            sensors,
            orientation,
            audio,
            cameras,
            has_flashlight,
            flashlight_on: false,
            volume_pct: 70,
            muted: false,
            hw_report: inv.format_report(),
            revision: 1,
        }
    }

    pub fn battery_pct_or_sim(&self) -> u8 {
        self.battery.as_ref().map_or(92, |b| b.capacity_pct)
    }

    pub fn is_charging(&self) -> bool {
        self.battery.as_ref().map_or(false, |b| b.charging)
    }
}

#[derive(Debug, Clone)]
pub enum HwCommand {
    SetBrightness(u8),
    SetWifi(bool),
    ScanWifi,
    ConnectWifi { ssid: String, password: String },
    DisconnectWifi,
    ForgetWifi { ssid: String },
    SetBluetooth(bool),
    SetAirplane(bool),
    SetFlashlight(bool),
    SetVolume(u8),
    SetMute(bool),
    RefreshNow,
}

/// Handle ringan non-blocking untuk UI membaca snapshot & mengirim perintah hardware.
pub struct HardwareService {
    snapshot: Arc<Mutex<HardwareSnapshot>>,
    tx: Sender<HwCommand>,
}

impl HardwareService {
    pub fn start() -> Self {
        let initial = HardwareSnapshot::initial();
        let snapshot = Arc::new(Mutex::new(initial));
        let (tx, rx) = mpsc::channel::<HwCommand>();
        let worker_snap = Arc::clone(&snapshot);

        let _ = thread::Builder::new()
            .name("os-hal-svc".into())
            .spawn(move || run_worker(worker_snap, rx));

        Self { snapshot, tx }
    }

    /// Ambil salinan snapshot terbaru tanpa blocking I/O.
    pub fn snapshot(&self) -> HardwareSnapshot {
        self.snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// Kirim perintah kontrol hardware ke background thread (non-blocking).
    pub fn send(&self, cmd: HwCommand) {
        let _ = self.tx.send(cmd);
    }
}

fn run_worker(shared: Arc<Mutex<HardwareSnapshot>>, rx: Receiver<HwCommand>) {
    loop {
        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(cmd) => {
                handle_command(&shared, cmd);
                // Drain queued commands immediately so rapid slider drags stay responsive.
                while let Ok(next) = rx.try_recv() {
                    handle_command(&shared, next);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                poll_periodic(&shared);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn handle_command(shared: &Arc<Mutex<HardwareSnapshot>>, cmd: HwCommand) {
    match cmd {
        HwCommand::SetBrightness(pct) => {
            if let Err(e) = power::set_brightness_pct(pct) {
                println!("[power] set brightness {}% gagal: {}", pct, e);
            }
            if let Ok(mut s) = shared.lock() {
                s.backlight = power::detect_backlight();
                s.revision += 1;
            }
        }
        HwCommand::SetWifi(enabled) => {
            let iface = shared
                .lock()
                .ok()
                .and_then(|s| s.radio.wifi_ifaces.first().map(|(i, _)| i.clone()));
            if let Some(iface) = iface {
                if enabled {
                    radio::allow_auto_connect();
                }
                let _ = radio::set_wifi_power(&iface, enabled);
            }
            let _ = rfkill_set("wifi", !enabled);
            poll_radio_only(shared);
        }
        HwCommand::ScanWifi => {
            // Scan bisa belasan detik; jalankan di thread sendiri agar slider tetap responsif.
            static SCAN_BUSY: AtomicBool = AtomicBool::new(false);
            if !SCAN_BUSY.swap(true, Ordering::SeqCst) {
                let shared = Arc::clone(shared);
                thread::spawn(move || {
                    scan_wifi(&shared);
                    SCAN_BUSY.store(false, Ordering::SeqCst);
                });
            }
        }
        HwCommand::ConnectWifi { ssid, password } => {
            let iface = shared
                .lock()
                .ok()
                .and_then(|s| s.radio.wifi_ifaces.first().map(|(i, _)| i.clone()));
            if let Ok(mut s) = shared.lock() {
                s.wifi_status_msg = format!("Connecting to {ssid}...");
                s.wifi_connecting = Some(ssid.clone());
                s.wifi_failed = None;
                s.revision += 1;
            }
            if let Some(i) = iface {
                // Di thread sendiri: menyambung bisa 30 detik, slider dll. jangan ikut tertahan.
                let shared = Arc::clone(shared);
                thread::spawn(move || {
                    match radio::connect_wifi(&i, &ssid, &password) {
                        Ok(ip) => {
                            if let Ok(mut s) = shared.lock() {
                                s.wifi_connecting = None;
                                s.wifi_connected_ssid = Some(ssid.clone());
                                s.wifi_ip = Some(ip.clone());
                                s.wifi_status_msg = format!("Connected: {ssid} ({ip})");
                                s.revision += 1;
                            }
                        }
                        Err(e) => {
                            if let Ok(mut s) = shared.lock() {
                                s.wifi_connecting = None;
                                s.wifi_failed = Some(ssid.clone());
                                s.wifi_status_msg = e;
                                s.revision += 1;
                            }
                        }
                    }
                    poll_radio_only(&shared);
                });
            } else if let Ok(mut s) = shared.lock() {
                s.wifi_status_msg = "No wlan interface".to_string();
                s.revision += 1;
            }
        }
        HwCommand::DisconnectWifi => {
            let iface = shared
                .lock()
                .ok()
                .and_then(|s| s.radio.wifi_ifaces.first().map(|(i, _)| i.clone()));
            if let Some(i) = iface {
                radio::disconnect_wifi(&i);
            }
            if let Ok(mut s) = shared.lock() {
                s.wifi_connected_ssid = None;
                s.wifi_ip = None;
                s.wifi_status_msg = "Disconnected".to_string();
                s.revision += 1;
            }
            poll_radio_only(shared);
        }
        HwCommand::ForgetWifi { ssid } => {
            let iface = shared
                .lock()
                .ok()
                .and_then(|s| s.radio.wifi_ifaces.first().map(|(i, _)| i.clone()));
            let result = iface.map_or_else(|| Err("No wlan interface".to_string()), |i| radio::forget_wifi(&i, &ssid));
            if let Ok(mut s) = shared.lock() {
                s.wifi_status_msg = match result {
                    Ok(()) => {
                        s.wifi_connected_ssid = None;
                        s.wifi_ip = None;
                        format!("Forgot {ssid}")
                    }
                    Err(e) => e,
                };
                s.revision += 1;
            }
            poll_radio_only(shared);
        }
        HwCommand::SetBluetooth(enabled) => {
            let _ = rfkill_set("bluetooth", !enabled);
            poll_radio_only(shared);
        }
        HwCommand::SetAirplane(enabled) => {
            let _ = rfkill_set("all", enabled);
            // rfkill tidak tersedia di sebagian kernel, jadi interface diatur langsung juga.
            static WIFI_BEFORE_AIRPLANE: AtomicBool = AtomicBool::new(false);
            if let Some(iface) = shared
                .lock()
                .ok()
                .and_then(|s| s.radio.wifi_ifaces.first().map(|(i, _)| i.clone()))
            {
                if enabled {
                    WIFI_BEFORE_AIRPLANE.store(radio::wifi_enabled(&iface), Ordering::SeqCst);
                    let _ = radio::set_wifi_power(&iface, false);
                } else if WIFI_BEFORE_AIRPLANE.swap(false, Ordering::SeqCst) {
                    let _ = radio::set_wifi_power(&iface, true);
                }
            }
            poll_radio_only(shared);
        }
        HwCommand::SetFlashlight(enabled) => {
            let _ = led::set_flashlight(enabled);
            if let Ok(mut s) = shared.lock() {
                s.flashlight_on = enabled;
                s.revision += 1;
            }
        }
        HwCommand::SetVolume(pct) => {
            let v = pct.min(100);
            let _ = audio::set_volume_pct(v);
            if let Ok(mut s) = shared.lock() {
                s.volume_pct = v;
                s.revision += 1;
            }
        }
        HwCommand::SetMute(muted) => {
            let _ = audio::set_mute(muted);
            if let Ok(mut s) = shared.lock() {
                s.muted = muted;
                s.revision += 1;
            }
        }
        HwCommand::RefreshNow => {
            let fresh = HardwareSnapshot::initial();
            if let Ok(mut s) = shared.lock() {
                let rev = s.revision + 1;
                let vol = s.volume_pct;
                let muted = s.muted;
                let fl = s.flashlight_on;
                *s = fresh;
                s.volume_pct = vol;
                s.muted = muted;
                s.flashlight_on = fl;
                s.revision = rev;
            }
        }
    }
}

fn scan_wifi(shared: &Arc<Mutex<HardwareSnapshot>>) {
    let iface = shared
        .lock()
        .ok()
        .and_then(|s| s.radio.wifi_ifaces.first().map(|(i, _)| i.clone()));
    if let Ok(mut s) = shared.lock() {
        s.wifi_status_msg = "Scanning Wi-Fi...".to_string();
        s.revision += 1;
    }
    if let Some(i) = iface {
        let (conn, ip) = radio::current_wifi_status(&i);
        match radio::scan_wifi_networks(&i) {
            Ok(nets) => {
                let ssids: Vec<String> = nets.iter().map(|n| n.ssid.clone()).collect();
                let msg = if let Some(ref c) = conn {
                    format!("Connected: {c}")
                } else if nets.is_empty() {
                    "No networks found".to_string()
                } else {
                    format!("Found {} network(s)", nets.len())
                };
                if let Ok(mut s) = shared.lock() {
                    s.wifi_networks = nets;
                    s.wifi_ssids = ssids;
                    s.wifi_connected_ssid = conn;
                    s.wifi_ip = ip;
                    s.wifi_status_msg = msg;
                    s.revision += 1;
                }
            }
            Err(e) => {
                if let Ok(mut s) = shared.lock() {
                    s.wifi_status_msg = e;
                    s.revision += 1;
                }
            }
        }
    } else if let Ok(mut s) = shared.lock() {
        s.wifi_status_msg = "No wlan interface".to_string();
        s.revision += 1;
    }
}

/// Cek & pulihkan koneksi, DHCP, NAT, dan jam di thread terpisah agar antrean perintah hardware
/// tidak tertahan. Hanya satu pengecekan yang boleh berjalan pada satu waktu.
fn heal_network_in_background(iface: String) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = thread::Builder::new().spawn(move || {
        radio::maintain_wifi(&iface);
        BUSY.store(false, Ordering::SeqCst);
    });
    if spawned.is_err() {
        BUSY.store(false, Ordering::SeqCst);
    }
}

fn poll_periodic(shared: &Arc<Mutex<HardwareSnapshot>>) {
    let battery = power::read_battery();
    let sensors = sensor::read_sensors();
    let orientation = sensors
        .accel
        .map(sensor::orientation_from_accel)
        .unwrap_or(Orientation::Portrait);
    let radio = radio::probe_radio();
    let (conn, ip) = radio
        .wifi_ifaces
        .first()
        .map(|(i, _)| radio::current_wifi_status(i))
        .unwrap_or((None, None));
    if let Some((iface, _)) = radio.wifi_ifaces.first() {
        heal_network_in_background(iface.clone());
    }
    let saved_wifi = radio::saved_wifi_ssids();
    let wifi_enabled = radio.wifi_ifaces.first().map(|(i, _)| radio::wifi_enabled(i));
    if let Ok(mut s) = shared.lock() {
        let prev_conn = s.wifi_connected_ssid.clone();
        s.battery = battery;
        s.sensors = sensors;
        s.orientation = orientation;
        s.radio = radio;
        s.wifi_connected_ssid = conn.clone();
        s.wifi_ip = ip.clone();
        if s.saved_wifi != saved_wifi {
            s.saved_wifi = saved_wifi;
            s.revision += 1;
        }
        if s.wifi_enabled != wifi_enabled {
            s.wifi_enabled = wifi_enabled;
            s.revision += 1;
        }
        if conn != prev_conn && s.wifi_connecting.is_none() {
            s.wifi_status_msg = match (&conn, &ip) {
                (Some(c), Some(addr)) => format!("Connected: {c} ({addr})"),
                (Some(c), None) => format!("Connected: {c}"),
                (None, _) => "Tap Scan to search Wi-Fi".to_string(),
            };
        }
        s.revision += 1;
    }
}

fn poll_radio_only(shared: &Arc<Mutex<HardwareSnapshot>>) {
    let radio = radio::probe_radio();
    let wifi_enabled = radio.wifi_ifaces.first().map(|(i, _)| radio::wifi_enabled(i));
    if let Ok(mut s) = shared.lock() {
        s.wifi_enabled = wifi_enabled;
        s.radio = radio;
        s.revision += 1;
    }
}

fn rfkill_set(target: &str, block: bool) -> bool {
    let action = if block { "block" } else { "unblock" };
    Command::new("rfkill")
        .args([action, target])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
