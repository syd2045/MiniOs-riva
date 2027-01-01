//! Wrapper syscall Linux minimal untuk PID 1 (terhubung langsung ke musl libc).

use os_hal::device::Device;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::raw::{c_char, c_int, c_long, c_ulong, c_void};
use std::os::unix::io::AsRawFd;
use std::ptr;

const LINUX_REBOOT_CMD_RESTART: c_int = 0x0123_4567;
const LINUX_REBOOT_CMD_POWER_OFF: c_int = 0x4321_fedc;
const LINUX_REBOOT_CMD_RESTART2: c_long = 0xA1B2_C3D4_u32 as c_long;
const LINUX_REBOOT_MAGIC1: c_long = 0xfee1_dead_u32 as c_long;
const LINUX_REBOOT_MAGIC2: c_long = 0x2812_1969;
const SYS_REBOOT: c_long = 142; // aarch64 __NR_reboot
const SYS_FINIT_MODULE: c_long = 273; // aarch64 __NR_finit_module
const MS_RDONLY: c_ulong = 1;
const S_IFCHR: u32 = 0o020000;
const S_IFBLK: u32 = 0o060000;

extern "C" {
    fn mount(
        source: *const c_char,
        target: *const c_char,
        filesystemtype: *const c_char,
        mountflags: c_ulong,
        data: *const c_void,
    ) -> c_int;
    fn mknod(pathname: *const c_char, mode: u32, dev: u64) -> c_int;
    fn swapon(path: *const c_char, swapflags: c_int) -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
    fn sync();
    fn reboot(cmd: c_int) -> c_int;
}

/// Mount filesystem virtual Linux (/proc, /sys, /dev, /tmp, /run).
pub fn mount_essential_filesystems() {
    let mounts = [
        ("proc", "/proc", "proc"),
        ("sysfs", "/sys", "sysfs"),
        ("devtmpfs", "/dev", "devtmpfs"),
        ("tmpfs", "/tmp", "tmpfs"),
        ("tmpfs", "/run", "tmpfs"),
    ];

    for (src, target, fstype) in mounts {
        if let Err(e) = fs::create_dir_all(target) {
            println!("[init] Gagal buat direktori {}: {}", target, e);
            continue;
        }
        let c_src = CString::new(src).unwrap();
        let c_target = CString::new(target).unwrap();
        let c_fstype = CString::new(fstype).unwrap();
        let rc = unsafe {
            mount(
                c_src.as_ptr(),
                c_target.as_ptr(),
                c_fstype.as_ptr(),
                0,
                ptr::null(),
            )
        };
        if rc != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(16) {
                println!("[init] Mount {} -> {} gagal: {}", src, target, err);
                if target == "/dev" {
                    populate_dev_from_sysfs();
                }
            }
        } else if target == "/dev" {
            println!("[init] devtmpfs aktif di /dev (mknod manual dilewati).");
        }
    }
    // Panel framebuffer jangan sampai ter-blank fbcon/kernel sebelum UI mengambil
    // alih (blanking MDSS membuat panel mati walau backlight dipulihkan).
    let _ = fs::write("/sys/class/graphics/fb0/blank", "0");
}

fn makedev(major: u64, minor: u64) -> u64 {
    ((major & 0xfff) << 8) | (minor & 0xff) | ((minor & !0xff) << 12) | ((major & !0xfff) << 32)
}

fn make_node(path: &str, mode: u32, major: u64, minor: u64) {
    if std::path::Path::new(path).exists() {
        return;
    }
    if let Some(parent) = std::path::Path::new(path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let c_path = CString::new(path).unwrap();
    unsafe {
        mknod(c_path.as_ptr(), mode, makedev(major, minor));
    }
}

fn parse_sys_dev(dev_file: &str) -> Option<(u64, u64)> {
    os_hal::storage::parse_sys_dev(std::path::Path::new(dev_file))
}

/// Fallback untuk kernel Android lama yang tidak memiliki `CONFIG_DEVTMPFS`.
fn populate_dev_from_sysfs() {
    let _ = fs::create_dir_all("/dev/input");
    let _ = fs::create_dir_all("/dev/graphics");
    let _ = fs::create_dir_all("/dev/block");

    make_node("/dev/null", S_IFCHR | 0o666, 1, 3);
    make_node("/dev/zero", S_IFCHR | 0o666, 1, 5);
    make_node("/dev/random", S_IFCHR | 0o666, 1, 8);
    make_node("/dev/urandom", S_IFCHR | 0o666, 1, 9);
    make_node("/dev/console", S_IFCHR | 0o600, 5, 1);
    make_node("/dev/ptmx", S_IFCHR | 0o666, 5, 2);

    if let Some((maj, min)) = parse_sys_dev("/sys/class/graphics/fb0/dev") {
        make_node("/dev/fb0", S_IFCHR | 0o660, maj, min);
        make_node("/dev/graphics/fb0", S_IFCHR | 0o660, maj, min);
    }
    if let Ok(entries) = fs::read_dir("/sys/class/input") {
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with("event") {
                if let Some((maj, min)) = parse_sys_dev(&format!("{}/dev", ent.path().display())) {
                    make_node(&format!("/dev/input/{}", name), S_IFCHR | 0o660, maj, min);
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/block") {
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if let Some((maj, min)) = parse_sys_dev(&format!("{}/dev", ent.path().display())) {
                make_node(&format!("/dev/{}", name), S_IFBLK | 0o660, maj, min);
                make_node(&format!("/dev/block/{}", name), S_IFBLK | 0o660, maj, min);
            }
        }
    }
    if let Some((maj, min)) = parse_sys_dev("/sys/class/misc/ashmem/dev") {
        make_node("/dev/ashmem", S_IFCHR | 0o666, maj, min);
    }
    if let Some((maj, min)) = parse_sys_dev("/sys/class/misc/ion/dev") {
        make_node("/dev/ion", S_IFCHR | 0o666, maj, min);
    }
    // FUSE wajib ada agar vold DockDroid bisa me-mount /storage/emulated/0 (data/OBB game & 3DMark).
    if let Some((maj, min)) = parse_sys_dev("/sys/class/misc/fuse/dev") {
        make_node("/dev/fuse", S_IFCHR | 0o666, maj, min);
    } else {
        make_node("/dev/fuse", S_IFCHR | 0o666, 10, 229);
    }
    for entry in &Device::get().sys_nodes {
        if let Some((maj, min)) = parse_sys_dev(&format!("/sys/class/{entry}/dev")) {
            let name = entry.rsplit('/').next().unwrap_or(entry);
            make_node(&format!("/dev/{name}"), S_IFCHR | 0o666, maj, min);
        }
    }
    for class_dir in ["video4linux", "rtc", "subsys", "fastrpc", "smdpkt", "ssc", "diag"] {
        let base = format!("/sys/class/{class_dir}");
        if let Ok(entries) = fs::read_dir(&base) {
            for ent in entries.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if let Some((maj, min)) = parse_sys_dev(&format!("{}/dev", ent.path().display())) {
                    make_node(&format!("/dev/{name}"), S_IFCHR | 0o660, maj, min);
                }
            }
        }
    }
    make_node("/dev/loop-control", S_IFCHR | 0o660, 10, 237);
    for i in 0..8 {
        make_node(&format!("/dev/loop{}", i), S_IFBLK | 0o660, 7, i as u64);
    }
    if let Some((maj, min)) = parse_sys_dev("/sys/class/qseecom/qseecom/dev") {
        make_node("/dev/qseecom", S_IFCHR | 0o660, maj, min);
    }
    println!("[init] Populated /dev nodes via sysfs (no devtmpfs).");
}

/// Menyalakan radio Wi-Fi melalui pintu tunggal `os_hal::radio::start_wifi_driver`.
#[allow(dead_code)]
pub fn spawn_wifi_autostart() {
    os_hal::radio::start_wifi_driver(Device::get());
}

/// Memuat modul kernel `.ko` menggunakan syscall `finit_module`.
pub fn load_kernel_module(path: &str) -> Result<(), String> {
    let file = File::open(path).map_err(|e| format!("open {}: {}", path, e))?;
    let empty = CString::new("").unwrap();
    let rc = unsafe { syscall(SYS_FINIT_MODULE, file.as_raw_fd(), empty.as_ptr(), 0 as c_int) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        // EEXIST (17) berarti modul sudah dimuat.
        if err.raw_os_error() != Some(17) {
            return Err(format!("finit_module {}: {}", path, err));
        }
    }
    Ok(())
}

/// Memuat modul QEMU playground (zram + virtio-gpu) jika tersedia di /lib/modules.
pub fn load_playground_modules() {
    let modules = [
        "zram.ko",
        "i2c-core.ko",
        "fb.ko",
        "backlight.ko",
        "drm_panel_orientation_quirks.ko",
        "drm.ko",
        "drm_kms_helper.ko",
        "fb_sys_fops.ko",
        "sysimgblt.ko",
        "sysfillrect.ko",
        "syscopyarea.ko",
        "drm_shmem_helper.ko",
        "drm_client_lib.ko",
        "virtio_dma_buf.ko",
        "virtio-gpu.ko",
        "evdev.ko",
        "virtio_input.ko",
    ];

    let mut loaded = 0usize;
    for m in modules {
        let path = format!("/lib/modules/{}", m);
        if fs::metadata(&path).is_ok() {
            match load_kernel_module(&path) {
                Ok(()) => loaded += 1,
                Err(e) => println!("[mod] {}", e),
            }
        }
    }
    if loaded > 0 {
        println!("[mod] {} modul kernel playground dimuat.", loaded);
    }
}

/// Resolusi node block device untuk kernel tanpa `devtmpfs`.
/// Jika path `/dev/block/platform/.../by-name/<part>` tidak ada, cari `PARTNAME=<part>` di `/sys/class/block/*/uevent`.
fn resolve_block_dev(src: &str) -> Option<String> {
    if src.starts_with('/') && fs::metadata(src).is_ok() {
        return Some(src.to_string());
    }
    let part = src.rsplit('/').next()?;
    for (name, dev_num) in os_hal::storage::find_block_devs_by_partname(part) {
        let dev_path = format!("/dev/block/{name}");
        if fs::metadata(&dev_path).is_err() {
            if let Some((maj, min)) = dev_num {
                make_node(&dev_path, S_IFBLK | 0o660, maj, min);
            }
        }
        if fs::metadata(&dev_path).is_ok() {
            return Some(dev_path);
        }
    }
    None
}

/// Buat symlink read-only ringan dari seluruh file di `src_dir` ke `dst_dir` bila belum ada.
fn link_firmware_dir(src_dir: &str, dst_dir: &str) {
    let Ok(entries) = fs::read_dir(src_dir) else {
        return;
    };
    let _ = fs::create_dir_all(dst_dir);
    let mut linked = 0usize;
    for ent in entries.flatten() {
        let src = ent.path();
        if !src.is_file() {
            continue;
        }
        let dst = std::path::Path::new(dst_dir).join(ent.file_name());
        if fs::symlink_metadata(&dst).is_ok() {
            continue;
        }
        if std::os::unix::fs::symlink(&src, &dst).is_ok() {
            linked += 1;
        }
    }
    if linked > 0 {
        println!("[fw] Symlink {} file firmware dari {} -> {}", linked, src_dir, dst_dir);
    }
}

/// Buat node `/dev/snd/*` dari `/sys/class/sound/*/dev` (untuk kernel tanpa devtmpfs
/// di mana soundcard `card0` muncul beberapa detik setelah boot).
pub fn populate_sound_nodes() {
    let Ok(entries) = fs::read_dir("/sys/class/sound") else {
        return;
    };
    let mut created = 0usize;
    for ent in entries.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name == "card0" || name.starts_with("card") {
            continue;
        }
        if let Some((maj, min)) = parse_sys_dev(&format!("{}/dev", ent.path().display())) {
            let dst = format!("/dev/snd/{name}");
            if !std::path::Path::new(&dst).exists() {
                make_node(&dst, S_IFCHR | 0o660, maj, min);
                created += 1;
            }
        }
    }
    if created > 0 {
        println!("[audio] Created {created} /dev/snd/* nodes.");
    }
}

/// Buka dan tahan handle `/dev/<nama>` untuk subsystem yang diminta `device.subsys_boot`
/// (mis. Qualcomm `subsys_adsp` agar ADSP, QRTR, dan RPMSG tetap `ONLINE` selama OS hidup).
pub fn start_subsystems(device: &Device) {
    let names = device.subsys_boot.clone();
    std::thread::spawn(move || {
        use std::sync::Mutex;
        static HANDLES: Mutex<Vec<File>> = Mutex::new(Vec::new());
        if !names.is_empty() {
            let _ = fs::write("/sys/module/firmware_class/parameters/path", "/lib/firmware");
            for name in names {
                let dev_path = format!("/dev/{name}");
                if !std::path::Path::new(&dev_path).exists() {
                    if let Some((maj, min)) = parse_sys_dev(&format!("/sys/class/subsys/{name}/dev")) {
                        make_node(&dev_path, S_IFCHR | 0o660, maj, min);
                    }
                }
                match File::open(&dev_path) {
                    Ok(f) => {
                        if let Ok(mut guard) = HANDLES.lock() {
                            guard.push(f);
                        }
                        println!("[subsys] {dev_path} keep-alive aktif.");
                    }
                    Err(e) => println!("[subsys] gagal buka {dev_path}: {e}"),
                }
            }
        }
        // Tunggu sebentar hingga soundcard ASoC (mis. msm8952-sku1-snd-card) selesai probe.
        for _ in 0..10 {
            if std::path::Path::new("/sys/class/sound/controlC0/dev").exists() {
                populate_sound_nodes();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        start_sensor_hub();
    });
}

fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path, exec_all: bool) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::create_dir_all(dst);
    let Ok(entries) = fs::read_dir(src) else { return };
    for ent in entries.flatten() {
        let from = ent.path();
        let to = dst.join(ent.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to, exec_all);
        } else if from.is_file() {
            if fs::copy(&from, &to).is_ok() {
                let mode = if exec_all { 0o755 } else { 0o777 };
                let _ = fs::set_permissions(&to, fs::Permissions::from_mode(mode));
            }
        }
    }
}

/// Auto-start daemon sensor hub (`qrtr-ns` + `sensors.qti`) bila bundle opsional
/// `/root/qti-min` disertakan oleh profil perangkat (0% hardcode major/device).
fn start_sensor_hub() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let src_root = std::path::Path::new("/root/qti-min");
    if !src_root.join("bin/qrtr-ns").exists() || !src_root.join("bin/sensors.qti").exists() {
        return;
    }

    // Tunggu hingga rootfs bionic (`/run/gpuroot/mnt`) tersedia.
    let mut ready = false;
    for _ in 0..40 {
        if std::path::Path::new("/run/gpuroot/mnt").is_dir()
            && std::path::Path::new("/sys/class/ssc/sensors/dev").exists()
        {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    if !ready {
        println!("[sensor] /run/gpuroot atau /sys/class/ssc/sensors/dev belum siap; dilewati.");
        return;
    }

    // Buat node /dev/sensors & /dev/diag secara dinamis (baik host maupun chroot).
    for (sys_path, name) in [
        ("/sys/class/ssc/sensors/dev", "sensors"),
        ("/sys/class/diag/diag/dev", "diag"),
    ] {
        if let Some((maj, min)) = parse_sys_dev(sys_path) {
            for prefix in ["/dev", "/run/gpuroot/dev"] {
                let dev_path = format!("{prefix}/{name}");
                let _ = fs::remove_file(&dev_path);
                make_node(&dev_path, S_IFCHR | 0o666, maj, min);
                let _ = fs::set_permissions(&dev_path, fs::Permissions::from_mode(0o666));
            }
        }
    }

    // Siapkan salinan writable /mnt/vendor/persist/sensors/ di dalam tmpfs chroot.
    let persist_src = std::path::Path::new("/mnt/vendor/persist/sensors");
    let persist_dst = std::path::Path::new("/run/gpuroot/mnt/vendor/persist/sensors");
    if persist_src.is_dir() {
        copy_dir_recursive(persist_src, persist_dst, false);
        let _ = fs::set_permissions(persist_dst, fs::Permissions::from_mode(0o777));
    }

    // Salin qti-min ke tmpfs chroot agar dapat dieksekusi oleh linker bionic.
    let qti_dst = std::path::Path::new("/run/gpuroot/mnt/qti-min");
    let _ = fs::remove_dir_all(qti_dst);
    copy_dir_recursive(src_root, qti_dst, true);

    const LD_PATH: &str =
        "/mnt/qti-min/lib64:/vendor/lib64:/system/lib64:/apex/com.android.runtime/lib64/bionic";

    let chroot_bin = ["/usr/sbin/chroot", "/sbin/chroot", "/usr/bin/chroot", "/bin/chroot"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .unwrap_or("chroot");

    let qrtr_log = File::create("/tmp/qrtr-ns.log")
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let qrtr_err = File::create("/tmp/qrtr-ns.err")
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    match Command::new(chroot_bin)
        .args(["/run/gpuroot", "/mnt/qti-min/bin/qrtr-ns", "-f", "1"])
        .env("LD_LIBRARY_PATH", LD_PATH)
        .stdin(Stdio::null())
        .stdout(qrtr_log)
        .stderr(qrtr_err)
        .spawn()
    {
        Ok(child) => println!("[sensor] qrtr-ns aktif (pid={}).", child.id()),
        Err(e) => {
            println!("[sensor] gagal jalankan qrtr-ns: {e}");
            return;
        }
    }

    std::thread::sleep(std::time::Duration::from_millis(1000));

    let sns_log = File::create("/tmp/sensors-qti.log")
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let sns_err = File::create("/tmp/sensors-qti.err")
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    match Command::new(chroot_bin)
        .args(["/run/gpuroot", "/mnt/qti-min/bin/sensors.qti"])
        .env("LD_LIBRARY_PATH", LD_PATH)
        .stdin(Stdio::null())
        .stdout(sns_log)
        .stderr(sns_err)
        .spawn()
    {
        Ok(child) => println!("[sensor] sensors.qti aktif (pid={}).", child.id()),
        Err(e) => println!("[sensor] gagal jalankan sensors.qti: {e}"),
    }
}

/// Mount partisi berdasarkan nama (`PARTNAME`) secara baca-tulis. `false` bila gagal.
pub fn mount_partition(name: &str, target: &str, fstype: &str) -> bool {
    mount_named(name, target, fstype, 0)
}

/// Seperti `mount_partition`, tetapi baca-saja.
pub fn mount_partition_ro(name: &str, target: &str, fstype: &str) -> bool {
    mount_named(name, target, fstype, MS_RDONLY)
}

pub fn unmount(target: &str) {
    extern "C" {
        fn umount(target: *const std::os::raw::c_char) -> std::os::raw::c_int;
    }
    if let Ok(dst) = CString::new(target) {
        unsafe { umount(dst.as_ptr().cast()) };
    }
}

fn mount_named(name: &str, target: &str, fstype: &str, flags: c_ulong) -> bool {
    let Some(dev) = resolve_block_dev(name) else {
        return false;
    };
    let _ = fs::create_dir_all(target);
    let (Ok(src), Ok(dst), Ok(ty)) = (CString::new(dev), CString::new(target), CString::new(fstype)) else {
        return false;
    };
    unsafe { mount(src.as_ptr(), dst.as_ptr(), ty.as_ptr(), flags, ptr::null()) == 0 }
}

pub fn bind_mount(src: &str, target: &str) -> bool {
    const MS_BIND: c_ulong = 4096;
    let (Ok(src), Ok(dst)) = (CString::new(src), CString::new(target)) else {
        return false;
    };
    unsafe { mount(src.as_ptr(), dst.as_ptr(), ptr::null(), MS_BIND, ptr::null()) == 0 }
}

pub fn mount_pstore() {
    let (src, dst) = (c"pstore", c"/sys/fs/pstore");
    unsafe { mount(src.as_ptr(), dst.as_ptr(), src.as_ptr(), 0, ptr::null()) };
}

/// Mount partisi firmware dari profil perangkat, read-only, lalu muat driver Wi-Fi.
pub fn mount_firmware(device: &Device) {
    for entry in &device.firmware {
        let mut parts = entry.split(',');
        let (Some(src), Some(target), Some(fstype)) = (parts.next(), parts.next(), parts.next()) else {
            println!("[fw] entri profil rusak: {entry}");
            continue;
        };
        let Some(dev_src) = resolve_block_dev(src) else {
            continue;
        };
        let _ = fs::create_dir_all(target);
        let c_src = CString::new(dev_src.as_str()).unwrap();
        let c_target = CString::new(target).unwrap();
        let c_fstype = CString::new(fstype).unwrap();
        let rc = unsafe {
            mount(
                c_src.as_ptr(),
                c_target.as_ptr(),
                c_fstype.as_ptr(),
                MS_RDONLY,
                ptr::null(),
            )
        };
        if rc == 0 {
            println!("[fw] Mounted {} -> {} (ro)", dev_src, target);
        } else {
            println!("[fw] Gagal mount {} -> {}: {}", dev_src, target, io::Error::last_os_error());
        }
    }

    // Tautkan symlink firmware dari /vendor/firmware_mnt/image/* -> /lib/firmware/
    // (0 byte salinan ekstra) agar subsys-pil-tz menemukan adsp/modem/mba.
    link_firmware_dir("/vendor/firmware_mnt/image", "/lib/firmware");

    // Muat driver Wi-Fi Prima/WCNSS jika tersedia di /lib/modules/wlan.ko
    if fs::metadata("/lib/modules/wlan.ko").is_ok() {
        match load_kernel_module("/lib/modules/wlan.ko") {
            Ok(()) => println!("[fw] wlan.ko berhasil dimuat."),
            Err(e) => println!("[fw] wlan.ko: {}", e),
        }
    }
}

/// Mengaktifkan ZRAM swap tanpa bergantung pada binary eksternal `mkswap`/`swapon`.
pub fn setup_zram(size_bytes: u64) -> Result<(), String> {
    let sys_zram = "/sys/block/zram0";
    if fs::metadata(sys_zram).is_err() {
        return Err("Perangkat /sys/block/zram0 tidak tersedia di kernel ini".to_string());
    }

    if fs::write(format!("{}/comp_algorithm", sys_zram), "lz4").is_err() {
        let _ = fs::write(format!("{}/comp_algorithm", sys_zram), "zstd");
    }
    fs::write(format!("{}/disksize", sys_zram), size_bytes.to_string())
        .map_err(|e| format!("Gagal set zram0 disksize: {}", e))?;

    let page_size: u64 = 4096;
    let last_page = (size_bytes / page_size).saturating_sub(1) as u32;
    let mut header = vec![0u8; page_size as usize];
    header[1024..1028].copy_from_slice(&1u32.to_le_bytes());
    header[1028..1032].copy_from_slice(&last_page.to_le_bytes());
    header[4086..4096].copy_from_slice(b"SWAPSPACE2");

    {
        let mut dev = OpenOptions::new()
            .write(true)
            .open("/dev/zram0")
            .map_err(|e| format!("Gagal buka /dev/zram0: {}", e))?;
        dev.write_all(&header)
            .map_err(|e| format!("Gagal tulis swap header ke /dev/zram0: {}", e))?;
    }

    let c_dev = CString::new("/dev/zram0").unwrap();
    let rc = unsafe { swapon(c_dev.as_ptr(), 0) };
    if rc != 0 {
        return Err(format!("swapon(/dev/zram0) gagal: {}", io::Error::last_os_error()));
    }

    Ok(())
}

/// Sinkronisasi disk lalu restart sistem.
pub fn system_reboot() {
    println!("[init] Melakukan sync dan reboot...");
    unsafe {
        sync();
        reboot(LINUX_REBOOT_CMD_RESTART);
    }
}

/// Sinkronisasi disk lalu matikan sistem.
pub fn system_poweroff() {
    println!("[init] Melakukan sync dan poweroff...");
    unsafe {
        sync();
        reboot(LINUX_REBOOT_CMD_POWER_OFF);
    }
}

/// Sinkronisasi disk lalu reboot langsung ke Fastboot Bootloader (`reboot bootloader`).
pub fn system_reboot_bootloader() {
    println!("[init] Melakukan sync dan reboot ke bootloader...");
    let arg = CString::new("bootloader").unwrap();
    unsafe {
        sync();
        #[cfg(target_arch = "aarch64")]
        {
            syscall(
                SYS_REBOOT,
                LINUX_REBOOT_MAGIC1,
                LINUX_REBOOT_MAGIC2,
                LINUX_REBOOT_CMD_RESTART2,
                arg.as_ptr(),
            );
        }
        // Fallback jika syscall tidak tersedia di arsitektur lain
        let _ = arg;
        reboot(LINUX_REBOOT_CMD_RESTART);
    }
}

/// Prioritas waktu nyata, satu urutan untuk seluruh OS: sentuhan, lalu jalur gambar, lalu app.
pub const PRIO_TOUCH: i32 = 2;
pub const PRIO_DISPLAY: i32 = 1;

/// Prioritas thread ini: `SCHED_FIFO` bila `prio` > 0, biasa bila 0. `false` bila ditolak kernel.
/// Thread dan program yang lahir dari sini selalu kembali ke prioritas biasa.
pub fn realtime(prio: i32) -> bool {
    extern "C" {
        fn pthread_self() -> c_ulong;
        fn pthread_setschedparam(thread: c_ulong, policy: c_int, param: *const [c_int; 12]) -> c_int;
    }
    const SCHED_OTHER: c_int = 0;
    const SCHED_FIFO: c_int = 1;
    const SCHED_RESET_ON_FORK: c_int = 0x4000_0000;
    // `sched_priority` ada di depan; sisanya ruang cadangan struct musl.
    let mut param = [0; 12];
    param[0] = prio;
    let policy = if prio > 0 { SCHED_FIFO } else { SCHED_OTHER };
    unsafe { pthread_setschedparam(pthread_self(), policy | SCHED_RESET_ON_FORK, &param) == 0 }
}
