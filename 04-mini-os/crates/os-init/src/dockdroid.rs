//! Orkestrasi lifecycle DockDroid (100% Rust IPC `/run/dockdroid/ctl`, pre-boot, launchApp, freeze/thaw, RAM cap, stop).

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::thread;

static BUSY: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static NET_READY: AtomicBool = AtomicBool::new(false);
static CLEAR_LOADING: AtomicBool = AtomicBool::new(false);
static KEEP_WARM: AtomicBool = AtomicBool::new(false);
static RAM_CAP_MB: AtomicU32 = AtomicU32::new(0);

static CTL_LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);
static CTL_CLIENT: Mutex<Option<UnixStream>> = Mutex::new(None);
static NOTIF_LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);
static NOTIF_QUEUE: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
static IME_LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);
static IME_PENDING: Mutex<Option<bool>> = Mutex::new(None);

const CTL_SOCK: &str = "/run/dockdroid/ctl";
const NOTIF_SOCK: &str = "/run/dockdroid/notif.sock";
const IME_SOCK: &str = "/run/dockdroid/ime.sock";
const NOTIF_QUEUE_MAX: usize = 16;

pub fn is_ready() -> bool {
    READY.load(Ordering::SeqCst)
}

/// Mode WSL2 desktop: jaga container Android selalu warm/thawed (0 ms freeze/thaw delay).
pub fn set_keep_warm(enable: bool) {
    KEEP_WARM.store(enable, Ordering::SeqCst);
    if enable {
        write_freeze_sysfs(false);
    }
}

pub fn take_clear_loading() -> bool {
    CLEAR_LOADING.swap(false, Ordering::SeqCst)
}

/// Bind Unix socket `/run/dockdroid/ctl` langsung dari `os-init` (menggantikan stub python3, hemat ~18 MB RAM).
pub fn init_ctl_server() {
    let _ = std::fs::create_dir_all("/run/dockdroid");
    let _ = std::fs::remove_file(CTL_SOCK);
    match UnixListener::bind(CTL_SOCK) {
        Ok(l) => {
            let _ = l.set_nonblocking(true);
            if let Ok(mut guard) = CTL_LISTENER.lock() {
                *guard = Some(l);
            }
            println!("[dockdroid-ctl] Rust IPC server aktif di {} (0 Python!).", CTL_SOCK);
        }
        Err(e) => println!("[dockdroid-ctl] Gagal bind {}: {}", CTL_SOCK, e),
    }
    let _ = std::fs::remove_file(NOTIF_SOCK);
    match UnixListener::bind(NOTIF_SOCK) {
        Ok(l) => {
            let _ = l.set_nonblocking(true);
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(NOTIF_SOCK, std::fs::Permissions::from_mode(0o666));
            }
            if let Ok(mut guard) = NOTIF_LISTENER.lock() {
                *guard = Some(l);
            }
            println!("[dockdroid-notif] Bridge aktif di {}.", NOTIF_SOCK);
        }
        Err(e) => println!("[dockdroid-notif] Gagal bind {}: {}", NOTIF_SOCK, e),
    }
    let _ = std::fs::remove_file(IME_SOCK);
    match UnixListener::bind(IME_SOCK) {
        Ok(l) => {
            let _ = l.set_nonblocking(true);
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(IME_SOCK, std::fs::Permissions::from_mode(0o666));
            }
            if let Ok(mut guard) = IME_LISTENER.lock() {
                *guard = Some(l);
            }
            println!("[dockdroid-ime] Bridge aktif di {}.", IME_SOCK);
        }
        Err(e) => println!("[dockdroid-ime] Gagal bind {}: {}", IME_SOCK, e),
    }
}

/// Ambil perubahan status IME Android terbaru (`Some(true)` = tampilkan keyboard, `Some(false)` = tutup).
pub fn take_ime_state() -> Option<bool> {
    IME_PENDING.lock().ok().and_then(|mut g| g.take())
}

fn poll_ime() {
    let mut accepted = Vec::new();
    if let Ok(guard) = IME_LISTENER.lock() {
        if let Some(ref l) = *guard {
            for _ in 0..8 {
                match l.accept() {
                    Ok((s, _)) => accepted.push(s),
                    Err(_) => break,
                }
            }
        }
    }
    for s in accepted {
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(20)));
        let mut buf = String::new();
        let _ = s.take(128).read_to_string(&mut buf);
        for line in buf.lines() {
            match line.trim() {
                "show" | "ime:show" | "1" => {
                    if let Ok(mut p) = IME_PENDING.lock() {
                        *p = Some(true);
                    }
                }
                "hide" | "ime:hide" | "0" => {
                    if let Ok(mut p) = IME_PENDING.lock() {
                        *p = Some(false);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Parse format notifikasi DockDroid: `<pkg>\t<title>\t<text>`.
fn parse_notif_line(line: &str) -> Option<(String, String, String)> {
    let mut parts = line.splitn(3, '\t');
    let pkg = parts.next()?.trim();
    let title = parts.next()?.trim();
    let text = parts.next()?.trim();
    if pkg.is_empty() && title.is_empty() {
        return None;
    }
    Some((pkg.to_string(), title.to_string(), text.to_string()))
}

/// Ambil seluruh notifikasi Android yang baru masuk dari `/run/dockdroid/notif.sock`.
pub fn take_notifications() -> Vec<(String, String, String)> {
    if let Ok(mut q) = NOTIF_QUEUE.lock() {
        std::mem::take(&mut *q)
    } else {
        Vec::new()
    }
}

fn poll_notifications() {
    let mut accepted = Vec::new();
    if let Ok(guard) = NOTIF_LISTENER.lock() {
        if let Some(ref l) = *guard {
            for _ in 0..8 {
                match l.accept() {
                    Ok((s, _)) => accepted.push(s),
                    Err(_) => break,
                }
            }
        }
    }
    for s in accepted {
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(50)));
        let mut buf = String::new();
        let _ = s.take(8192).read_to_string(&mut buf);
        if let Ok(mut q) = NOTIF_QUEUE.lock() {
            for item in buf.lines().filter_map(parse_notif_line) {
                if q.len() >= NOTIF_QUEUE_MAX {
                    q.remove(0);
                }
                q.push(item);
            }
        }
    }
}

/// Terima koneksi daemon `dockdroid` dan notifikasi secara non-blocking (dipanggil dari loop layar).
pub fn poll_ctl() {
    poll_notifications();
    poll_ime();
    let accepted = if let Ok(guard) = CTL_LISTENER.lock() {
        guard.as_ref().and_then(|l| l.accept().ok()).map(|(s, _)| s)
    } else {
        None
    };
    if let Some(stream) = accepted {
        let _ = stream.set_nonblocking(true);
        if let Ok(mut c) = CTL_CLIENT.lock() {
            *c = Some(stream);
        }
        println!("[dockdroid-ctl] Daemon dockdroid terhubung ke /run/dockdroid/ctl.");
        // Sinkronkan RAM cap aktif ke daemon yang baru terhubung.
        let cap = RAM_CAP_MB.load(Ordering::SeqCst);
        let _ = send_ctl(&format!("R {cap}\n"));
    }
}

fn send_ctl(msg: &str) -> bool {
    poll_ctl();
    if let Ok(mut guard) = CTL_CLIENT.lock() {
        if let Some(ref mut s) = *guard {
            match s.write_all(msg.as_bytes()) {
                Ok(()) => return true,
                Err(_) => {
                    *guard = None;
                }
            }
        }
    }
    false
}

/// Fallback sysfs langsung hanya bila daemon `ctl` belum tersambung.
fn write_freeze_sysfs(frozen: bool) {
    let v2 = "/sys/fs/cgroup/dockdroid/android/cgroup.freeze";
    let v1 = "/sys/fs/cgroup/freezer/dockdroid/android/freezer.state";
    if Path::new(v2).exists() {
        let _ = std::fs::write(v2, if frozen { "1" } else { "0" });
    } else if Path::new(v1).exists() {
        let _ = std::fs::write(v1, if frozen { "FROZEN" } else { "THAWED" });
    } else {
        println!("[dockdroid] freezer cgroup belum ada, freeze={frozen} dilewati.");
    }
}

pub fn notify_focus(pkg: &str) {
    // Thaw sysfs langsung (<0.05 ms) + kirim event F ke daemon agar 0% kemungkinan nyangkut frozen.
    write_freeze_sysfs(false);
    let p = if pkg.is_empty() { "android" } else { pkg };
    let _ = send_ctl(&format!("F {p}\n"));
}

pub fn notify_blur(pkg: &str) {
    if KEEP_WARM.load(Ordering::SeqCst) {
        return;
    }
    let p = if pkg.is_empty() { "android" } else { pkg };
    if !send_ctl(&format!("B {p}\n")) {
        write_freeze_sysfs(true);
    }
}

pub fn freeze_now() {
    if KEEP_WARM.load(Ordering::SeqCst) {
        return;
    }
    if !send_ctl("Z\n") {
        write_freeze_sysfs(true);
    }
}

/// K4: bila `KEEP_WARM` aktif (freezer per-app Android `use_freezer=true`), jangan membekukan
/// seluruh container saat layar mati agar push FCM (`com.google.android.gms`) tetap hidup.
/// Dipanggil tiap putaran layar, hanya bekerja saat keadaannya berubah.
pub fn follow_screen(screen_off: bool) {
    static FROZEN: AtomicBool = AtomicBool::new(false);
    if KEEP_WARM.load(Ordering::SeqCst) {
        if FROZEN.swap(false, Ordering::SeqCst) {
            notify_focus("android");
        }
        return;
    }
    // Jangan membekukan Android yang masih boot atau sedang membuka app.
    let want = screen_off && READY.load(Ordering::SeqCst) && !BUSY.load(Ordering::SeqCst);
    if FROZEN.swap(want, Ordering::SeqCst) == want {
        return;
    }
    if want {
        if !send_ctl("Z\n") {
            write_freeze_sysfs(true);
        }
    } else {
        notify_focus("android");
    }
    println!("[dockdroid] layar {}: Android {}", if screen_off { "mati" } else { "menyala" }, if want { "dibekukan" } else { "dicairkan" });
}

pub fn set_ram_cap(mb: u32) {
    let val = if mb == 0 { 0 } else { mb.clamp(1024, 3072) };
    RAM_CAP_MB.store(val, Ordering::SeqCst);
    if !send_ctl(&format!("R {val}\n")) {
        let _ = std::fs::write("/sys/fs/cgroup/dockdroid/android/memory.high", "max");
        if val == 0 {
            let _ = std::fs::write("/sys/fs/cgroup/dockdroid/android/memory.max", "max");
        } else {
            let max = (val as u64) * 1024 * 1024;
            let _ = std::fs::write("/sys/fs/cgroup/dockdroid/android/memory.max", max.to_string());
        }
    }
}

fn dockdroid_bin() -> &'static str {
    for p in [
        "/var/lib/dockdroid/dockdroid",
        "/root/dockdroid",
        "/usr/local/bin/dockdroid",
    ] {
        if Path::new(p).exists() {
            return p;
        }
    }
    "/var/lib/dockdroid/dockdroid"
}

/// Kirim tombol Home Android (`KEYCODE_HOME = 3`) secara asinkron agar app Android
/// (mis. Brave/Chromium) langsung pause rendering tersembunyi (0% CPU) saat kembali ke launcher.
pub fn send_home_key() {
    thread::spawn(|| {
        let gpid = match std::fs::read_to_string("/run/dockdroid/guest.pid") {
            Ok(s) => s.trim().to_string(),
            Err(_) => return,
        };
        if gpid.is_empty() || !Path::new(&format!("/proc/{gpid}")).exists() {
            return;
        }
        let dd_bin = dockdroid_bin();
        let _ = Command::new(dd_bin)
            .args(["exec", &gpid, "/system/bin/input", "keyevent", "3"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

pub fn stop_container() {
    READY.store(false, Ordering::SeqCst);
    NET_READY.store(false, Ordering::SeqCst);
    let _ = std::fs::remove_file("/run/dockdroid/boot_ok");
    if !send_ctl("S\n") {
        write_freeze_sysfs(false);
        if let Ok(pid_str) = std::fs::read_to_string("/run/dockdroid/guest.pid") {
            let pid = pid_str.trim();
            if !pid.is_empty() {
                let _ = Command::new("/bin/kill").args(["-9", pid]).status();
            }
        }
        let _ = std::fs::remove_file("/run/dockdroid/guest.pid");
    }
    println!("[dockdroid-ui] Container stop dikirim.");
}

/// Ringkasan status runtime DockDroid (PID, READY, dan pemakaian RAM cgroup).
pub fn status_summary() -> String {
    let gpid = std::fs::read_to_string("/run/dockdroid/guest.pid")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".to_string());
    let dir = "/sys/fs/cgroup/dockdroid/android";
    let cur = std::fs::read_to_string(format!("{dir}/memory.current"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|b| format!("{} MB", b / (1024 * 1024)))
        .unwrap_or_else(|| "n/a".to_string());
    let max = std::fs::read_to_string(format!("{dir}/memory.max"))
        .ok()
        .map(|s| {
            let t = s.trim();
            t.parse::<u64>()
                .map(|b| format!("{} MB", b / (1024 * 1024)))
                .unwrap_or_else(|_| t.to_string())
        })
        .unwrap_or_else(|| "n/a".to_string());
    let frozen = std::fs::read_to_string(format!("{dir}/cgroup.freeze"))
        .map(|s| s.trim() == "1")
        .or_else(|_| {
            std::fs::read_to_string("/sys/fs/cgroup/freezer/dockdroid/android/freezer.state")
                .map(|s| s.trim() == "FROZEN")
        })
        .unwrap_or(false);
    let cpus = std::fs::read_to_string(format!("{dir}/cpuset.cpus"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "all".to_string());
    let procs = std::fs::read_to_string(format!("{dir}/cgroup.procs"))
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
        .unwrap_or(0);
    format!(
        "ready={} pid={} mem={}/{} cpus={} frozen={} procs={}",
        is_ready(),
        gpid,
        cur,
        max,
        cpus,
        frozen,
        procs
    )
}

fn apply_device_env(cmd: &mut Command) {
    let dev = os_hal::device::Device::get();
    let panel_w = os_hal::device::panel_size().map(|(w, _)| w).unwrap_or(0);
    let lcd_dpi = dev.resolved_lcd_density(panel_w);
    let gpu_nodes_csv = dev
        .gpu_nodes
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(",");
    cmd.env("DD_RAM_CAP", RAM_CAP_MB.load(Ordering::SeqCst).to_string())
        .env("DD_EGL", &dev.egl)
        .env("DD_GPU_NODES", &dev.gpu_nodes)
        .env("DD_GPU_NODES_CSV", &gpu_nodes_csv)
        .env("DD_GPU_PROPS", &dev.gpu_props)
        .env("DD_LCD_DPI", lcd_dpi.to_string())
        .env("DD_APP_CORES", &dev.app_cores)
        .env("DD_AUDIO_HAL", &dev.audio_hal)
        .env("DD_MODEM_DRIVER", &dev.modem_driver)
        .env("DD_BT_DRIVER", &dev.bt_driver)
        .env("DD_CAMERA_BACKEND", &dev.camera_backend);
}

/// Pre-boot DockDroid segera saat OS menyala (0 ms delay) lewat `dockdroid up`.
pub fn spawn_preboot() {
    // Tanpa image Android, `dockdroid up` pasti gagal; jangan dijalankan.
    if !Path::new("/var/lib/dockdroid/images/system.img").exists() {
        return;
    }
    thread::spawn(|| {
        let dd_bin = dockdroid_bin();
        let mut cmd = Command::new(dd_bin);
        cmd.arg("up");
        apply_device_env(&mut cmd);
        match cmd.status() {
            Ok(s) if s.success() => {
                READY.store(true, Ordering::SeqCst);
                NET_READY.store(true, Ordering::SeqCst);
                if KEEP_WARM.load(Ordering::SeqCst) {
                    write_freeze_sysfs(false);
                } else if !BUSY.load(Ordering::SeqCst) {
                    freeze_now();
                }
            }
            Ok(s) => {
                let _ = std::fs::write(
                    "/root/dockdroid_boot.log",
                    format!("[dockdroid-preboot] dockdroid up exit={:?}\n", s.code()),
                );
            }
            Err(e) => {
                let _ = std::fs::write(
                    "/root/dockdroid_boot.log",
                    format!("[dockdroid-preboot] Gagal jalankan {dd_bin} up: {e}\n"),
                );
                println!("[dockdroid-preboot] Gagal jalankan {dd_bin} up: {e}");
            }
        }
    });
}

/// Thaw DockDroid + buka paket Android lewat `dockdroid launch <pkg>` (zero shell script).
pub fn launch_app(pkg: String) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    notify_focus(&pkg);
    thread::spawn(move || {
        let dd_bin = dockdroid_bin();
        let mut cmd = Command::new(dd_bin);
        cmd.args(["launch", &pkg]);
        apply_device_env(&mut cmd);
        match cmd.status() {
            Ok(s) if s.success() => {
                READY.store(true, Ordering::SeqCst);
                NET_READY.store(true, Ordering::SeqCst);
            }
            Ok(s) => {
                let _ = std::fs::remove_file("/run/dockdroid/boot_ok");
                println!("[dockdroid-ui] dockdroid launch {pkg} FAILED exit={:?}", s.code());
            }
            Err(e) => println!("[dockdroid-ui] dockdroid launch spawn error: {e}"),
        }
        CLEAR_LOADING.store(true, Ordering::SeqCst);
        BUSY.store(false, Ordering::SeqCst);
    });
}

/// Paksa tutup satu paket Android di dalam container (`am force-stop`) untuk membebaskan RAM.
/// Non-blocking agar animasi Task View tidak tersendat.
pub fn force_stop_app(pkg: String) {
    let valid = !pkg.is_empty()
        && pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !valid {
        return;
    }
    thread::spawn(move || {
        if !READY.load(Ordering::SeqCst) {
            return;
        }
        let Ok(gpid_raw) = std::fs::read_to_string("/run/dockdroid/guest.pid") else {
            return;
        };
        let gpid = gpid_raw.trim().to_string();
        if gpid.is_empty() || !Path::new(&format!("/proc/{gpid}")).exists() {
            return;
        }
        let dd_bin = dockdroid_bin();
        // Wajib --uid 2000 (shell): di Android 13, am force-stop sebagai uid=0 gagal diam-diam (exit 255).
        let st = Command::new(dd_bin)
            .args(["exec", "--uid", "2000", &gpid, "/system/bin/am", "force-stop", &pkg])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        println!("[dockdroid-ui] force-stop {pkg} -> {:?}", st.map(|s| s.code()));
    });
}

/// Atur skala resolusi render Android (`wm size` + `wm density` proporsional) untuk FSR/FastCAS.
/// `pct == 100` mereset kembali ke resolusi native layar.
pub fn set_render_scale(pct: u32) {
    let pct = pct.clamp(40, 100);
    thread::spawn(move || {
        if !READY.load(Ordering::SeqCst) {
            return;
        }
        let Ok(gpid_raw) = std::fs::read_to_string("/run/dockdroid/guest.pid") else {
            return;
        };
        let gpid = gpid_raw.trim().to_string();
        if gpid.is_empty() || !Path::new(&format!("/proc/{gpid}")).exists() {
            return;
        }
        let dd_bin = dockdroid_bin();
        if pct >= 100 {
            let _ = Command::new(dd_bin)
                .args(["exec", "--uid", "2000", &gpid, "/system/bin/wm", "size", "reset"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let _ = Command::new(dd_bin)
                .args(["exec", "--uid", "2000", &gpid, "/system/bin/wm", "density", "reset"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            println!("[dockdroid-ui] render scale -> reset (100% native)");
            return;
        }
        let (nat_w, nat_h) = os_hal::device::panel_size().unwrap_or((720, 1280));
        let mut sw = (nat_w * pct + 50) / 100;
        let mut sh = (nat_h * pct + 50) / 100;
        if sw & 1 == 1 { sw += 1; }
        if sh & 1 == 1 { sh += 1; }
        let sw = sw.max(240);
        let sh = sh.max(320);
        // DPI proporsional agar target layout tetap sw360dp (tidak terlihat membesar/tablet).
        let dpi = ((sw * 160 + 180) / 360).max(120);
        let size_arg = format!("{sw}x{sh}");
        let dpi_arg = dpi.to_string();
        let _ = Command::new(dd_bin)
            .args(["exec", "--uid", "2000", &gpid, "/system/bin/wm", "size", &size_arg])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        let _ = Command::new(dd_bin)
            .args(["exec", "--uid", "2000", &gpid, "/system/bin/wm", "density", &dpi_arg])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        println!("[dockdroid-ui] render scale -> {pct}% ({size_arg} @ {dpi_arg} dpi)");
    });
}
