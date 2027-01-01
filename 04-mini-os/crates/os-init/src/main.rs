mod charger;
mod dockdroid;
mod fb_device;
mod guard;
mod screen;
mod android;
mod gpu_ui;
mod input;
mod perf;
mod subsystem;
mod sys;
mod usb_debug;
mod wl_compositor;
mod wslg_runner;

use std::fs;
use std::io::{self, BufRead, Write};
use std::thread;
use std::time::Duration;

use os_hal::board::Board;
use os_hal::device::Device;
use os_hal::ports::{CameraPort, ModemPort};
use os_hal::probe::HwInventory;
use os_hal::RuntimeTarget;
use perf::PerfProfile;
use subsystem::{SubsystemKind, SubsystemManager};

/// Perangkat fisik yang diprofilkan, atau QEMU.
fn detect_target(device: &Device) -> RuntimeTarget {
    if let Ok(compatible) = fs::read_to_string("/proc/device-tree/compatible") {
        if device.matches(&compatible) {
            return RuntimeTarget::Phone;
        }
    }
    RuntimeTarget::QemuVirt
}

/// Batas Turbo bila DockDroid tidak pernah siap.
const BOOT_TURBO_MAX_SECS: u32 = 90;
/// Jendela waktu deteksi crash beruntun (detik) untuk masuk ke fastboot.
const CRASH_FASTBOOT_WINDOW_SECS: u64 = 60;
const CRASH_LOG_RUN: &str = "/run/os-crash.log";
const CRASH_LOG_PERSIST: &str = "/var/lib/minios/last-crash.log";

#[cfg(target_os = "linux")]
extern "C" {
    fn fork() -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn getpid() -> i32;
}

/// Pasang panic hook yang mencatat panic dari thread mana pun lalu menghentikan proses utama
/// dengan kode keluar 101 supaya supervisor PID 1 segera mendeteksi dan menyelamatkan HP.
fn install_crash_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("[crash] panic: {info}\n");
        eprint!("{msg}");
        let _ = fs::write(CRASH_LOG_RUN, &msg);
        if let Some(parent) = std::path::Path::new(CRASH_LOG_PERSIST).parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(CRASH_LOG_PERSIST, &msg);
        std::process::exit(101);
    }));
}

/// Fork sebelum ada thread apa pun: PID 1 tetap ringan sebagai pengawas & pembersih zombie,
/// sedangkan proses anak menjalankan seluruh isi Mini OS (termasuk USB debug, UI, & DockDroid).
#[cfg(target_os = "linux")]
fn supervisor_fork() {
    if unsafe { getpid() } != 1 {
        return;
    }
    let started = std::time::Instant::now();
    let child_pid = unsafe { fork() };
    if child_pid < 0 {
        eprintln!("[supervisor] fork gagal ({}), lanjut tanpa pengawas", io::Error::last_os_error());
        return;
    }
    if child_pid == 0 {
        install_crash_panic_hook();
        return;
    }
    println!("[supervisor] PID 1 aktif mengawasi proses utama PID {child_pid}");
    loop {
        let mut status: i32 = 0;
        let pid = unsafe { waitpid(-1, &mut status, 0) };
        if pid < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(4) {
                continue; // EINTR
            }
            thread::sleep(Duration::from_millis(200));
            continue;
        }
        if pid == child_pid {
            let uptime = started.elapsed().as_secs();
            let note = format!(
                "[supervisor] proses utama PID {child_pid} keluar (status={status:#x}, uptime={uptime}s)\n"
            );
            eprint!("{note}");
            let _ = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(CRASH_LOG_RUN)
                .and_then(|mut f| f.write_all(note.as_bytes()));
            if let Some(parent) = std::path::Path::new(CRASH_LOG_PERSIST).parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(CRASH_LOG_PERSIST)
                .and_then(|mut f| f.write_all(note.as_bytes()));

            if uptime < CRASH_FASTBOOT_WINDOW_SECS {
                eprintln!("[supervisor] crash terlalu cepat (< {CRASH_FASTBOOT_WINDOW_SECS}s) -> reboot ke bootloader!");
                sys::system_reboot_bootloader();
            } else {
                eprintln!("[supervisor] reboot sistem untuk memulihkan Mini OS...");
                sys::system_reboot();
            }
            loop {
                thread::sleep(Duration::from_secs(60));
            }
        }
        // Selain child_pid: zombie proses yatim sudah dibersihkan oleh waitpid(-1).
    }
}

#[cfg(not(target_os = "linux"))]
fn supervisor_fork() {}

fn print_help() {
    println!("Perintah tersedia:");
    println!("  help     - Tampilkan daftar perintah");
    println!("  info     - Info target runtime & uptime");
    println!("  mem      - Ringkasan memori & ZRAM (/proc/meminfo)");
    println!("  mounts   - Daftar filesystem ter-mount (/proc/mounts)");
    println!("  hal      - Status HAL Telepon & Kamera");
    println!("  turbo    - Aktifkan 100% CPU/GPU Performance");
    println!("  balanced - Kembalikan ke mode harian Balanced");
    println!("  subsys   - Status Cgroup v2 & rootfs subsistem");
    println!("  apk-start  - Nyalakan container DockDroid (Rust)");
    println!("  apk-stop   - Matikan DockDroid & bebaskan RAM");
    println!("  apk-status - Status DockDroid & pemakaian RAM cgroup");
    println!("  apk-launch <pkg> - Jalankan APK lewat DockDroid");
    println!("  freeze-apk - Bekukan container DockDroid (CPU 0% + ZRAM reclaim)");
    println!("  thaw-apk   - Bangunkan kembali container DockDroid");
    println!("  rootfs   - Masuk shell Alpine rootfs (/mnt/rootfs)");
    println!("  reboot   - Restart sistem");
    println!("  poweroff - Matikan sistem");
}

fn print_meminfo() {
    match fs::read_to_string("/proc/meminfo") {
        Ok(content) => {
            for line in content.lines().take(6) {
                println!("  {}", line);
            }
            for line in content.lines().filter(|l| l.starts_with("Swap")) {
                println!("  {}", line);
            }
        }
        Err(e) => println!("Gagal membaca /proc/meminfo: {}", e),
    }
}

fn run_shell(target: RuntimeTarget, subsys: SubsystemManager) {
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();

    loop {
        print!("rust-os> ");
        let _ = io::stdout().flush();

        match lines.next() {
            Some(Ok(line)) => {
                let cmd = line.trim();
                match cmd {
                    "" => {}
                    "help" => print_help(),
                    "info" => {
                        let uptime = fs::read_to_string("/proc/uptime").unwrap_or_default();
                        println!("Target : {:?}", target);
                        println!("Uptime : {}", uptime.trim());
                    }
                    "mem" => print_meminfo(),
                    "mounts" => match fs::read_to_string("/proc/mounts") {
                        Ok(m) => print!("{}", m),
                        Err(e) => println!("Gagal membaca /proc/mounts: {}", e),
                    },
                    "hal" => {
                        let board = Board::global();
                        let wifi = board.wifi_port();
                        let modem = board.modem_port();
                        let cam = board.camera_port();
                        println!("Wi-Fi    : LinuxWifiPort (iface={})", wifi.iface);
                        println!("Modem    : ProbeModemPort ({:?})", modem.snapshot(0));
                        println!("Camera   : V4l2CameraPort ({} perangkat)", cam.list().len());
                        print!("{}", board.format_summary());
                    }
                    "turbo" => perf::apply_profile(PerfProfile::Turbo100),
                    "balanced" => perf::apply_profile(PerfProfile::Balanced),
                    "subsys" => {
                        println!("Cgroup v2  : {}", subsys.is_cgroup_ready());
                        println!("Rootfs     : {:?}", subsys.rootfs_path());
                        println!("DockDroid  : {}", dockdroid::status_summary());
                        println!("WindowsExe : {}", subsys.group_summary(SubsystemKind::WindowsExe));
                    }
                    "apk-start" => {
                        dockdroid::spawn_preboot();
                        println!("[apk] DockDroid pre-boot dimulai.");
                    }
                    "apk-stop" => {
                        dockdroid::stop_container();
                        println!("[apk] DockDroid dihentikan.");
                    }
                    "apk-status" => {
                        println!("DockDroid  : {}", dockdroid::status_summary());
                    }
                    s if s.starts_with("apk-launch ") => {
                        let pkg = s.trim_start_matches("apk-launch ").trim();
                        if pkg.is_empty()
                            || !pkg
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                        {
                            println!("[apk] Nama paket tidak valid: '{}'", pkg);
                        } else {
                            perf::boost_temporarily(4000);
                            dockdroid::launch_app(pkg.to_string());
                            println!("[apk] Meluncurkan '{}' via DockDroid...", pkg);
                        }
                    }
                    "rootfs" => {
                        if let Err(e) = subsys.exec_in_rootfs("") {
                            println!("rootfs error: {}", e);
                        }
                    }
                    s if s.starts_with("rootfs ") => {
                        let arg = s.trim_start_matches("rootfs ").trim();
                        if let Err(e) = subsys.exec_in_rootfs(arg) {
                            println!("rootfs error: {}", e);
                        }
                    }
                    "freeze-apk" => {
                        dockdroid::freeze_now();
                        println!("freeze dockdroid: dikirim (Z)");
                    }
                    "thaw-apk" => {
                        dockdroid::notify_focus("android");
                        println!("thaw dockdroid: dikirim (F)");
                    }
                    "reboot" => sys::system_reboot(),
                    "poweroff" => sys::system_poweroff(),
                    other => println!("Perintah tidak dikenal: '{}' (ketik 'help')", other),
                }
            }
            Some(Err(_)) | None => {
                thread::sleep(Duration::from_secs(60));
            }
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--wslg") {
        if let Err(e) = wslg_runner::run_wslg() {
            eprintln!("[wslg] Error: {}", e);
            std::process::exit(1);
        }
        return;
    }
    sys::mount_essential_filesystems();

    println!("==========================================");
    println!("  Mini OS - PID 1 Init Starting           ");
    println!("==========================================");

    sys::load_playground_modules();

    let board = Board::global();
    let device = board.device;
    let issues = device.validate();
    if !issues.is_empty() {
        println!("[init] PERINGATAN profil perangkat: {:?}", issues);
    }
    let target = detect_target(device);
    println!("[init] Runtime target: {:?}", target);

    let subsys = SubsystemManager::init();
    if target == RuntimeTarget::Phone {
        guard::harden_soc();
        // Rootfs sungguhan sudah menyimpan `/var/lib` sendiri.
        if subsys.rootfs_path().is_none() {
            guard::persist_state();
        }
        guard::wifi_firmware();
        // Fork saat masih single-threaded (sesudah switch_root, sebelum ada thread background).
        // `usb_debug` & mode charger WAJIB berjalan di proses anak agar supervisor PID 1 tidak
        // pernah memegang port 2323 atau mencuri exit status `Command` lewat `waitpid(-1)`.
        supervisor_fork();
        guard::start_blackbox();
        usb_debug::start_usb_debug_async();
        if charger::should_enter_charger_mode() {
            charger::run_charger_loop();
        }
    }
    // Android yang menyala dengan jam 1970 memajukan jam sendiri ke tanggal pembuatannya.
    os_hal::clock::restore();
    if target == RuntimeTarget::Phone {
        // Mount partisi firmware SETELAH switch_root supaya tetap terlihat di rootfs aktif.
        sys::mount_firmware(device);
        sys::start_subsystems(device);
    }
    // Auto-discovery hardware universal (Xiaomi, Samsung, QEMU, dll.)
    let hw_inv = HwInventory::scan();
    let hw_report = hw_inv.format_report();
    print!("{}", hw_report);
    let _ = fs::write("/run/os-hw-report.txt", &hw_report);
    if subsys.is_cgroup_ready() {
        let _ = subsys.prepare_group_limits(SubsystemKind::WindowsExe, 768, 1024);
        if !device.app_cores.is_empty() {
            let _ = subsys.pin_cores(SubsystemKind::WindowsExe, &device.app_cores);
        }
    }
    dockdroid::set_ram_cap(device.android_ram_cap_mb);
    perf::tune_zram_and_io();
    // Turbo hanya selama boot; sesudahnya clock naik saat disentuh atau app Android di depan.
    perf::apply_profile(PerfProfile::Turbo100);
    thread::spawn(|| {
        for _ in 0..BOOT_TURBO_MAX_SECS {
            thread::sleep(Duration::from_secs(1));
            if dockdroid::is_ready() {
                break;
            }
        }
        perf::finish_boot();
    });
    perf::lock_ui_memory();

    match sys::setup_zram(device.zram_mb * 1024 * 1024) {
        Ok(()) => println!("[init] ZRAM {} MB aktif.", device.zram_mb),
        Err(msg) => println!("[init] ZRAM dilewati: {}", msg),
    }

    let target_label = match target {
        RuntimeTarget::QemuVirt => "QEMU VIRT".to_string(),
        RuntimeTarget::Phone => device.name.to_uppercase(),
    };
    // Dipakai UI selama proses hidup.
    let target_label: &'static str = Box::leak(target_label.into_boxed_str());

    match screen::start_interactive_ui(target_label) {
        Ok((w, h)) => println!("[ui] Layar framebuffer interaktif aktif ({}x{}).", w, h),
        Err(msg) => println!("[ui] Framebuffer belum tersedia: {}", msg),
    }

    println!("[init] Ketik 'help' untuk daftar perintah shell.");
    run_shell(target, subsys);
}
