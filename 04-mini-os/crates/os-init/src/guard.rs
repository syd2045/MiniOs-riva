//! Pengaman HP fisik: crash firmware tidak mereset SoC, pengaturan bertahan setelah
//! mati, dan log kernel direkam ke penyimpanan ("kotak hitam") untuk diagnosis.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::sys;

/// Lama perekaman kotak hitam sejak boot.
const BLACKBOX_SECS: u32 = 180;

extern "C" {
    fn klogctl(cmd: i32, buf: *mut u8, len: i32) -> i32;
    fn sync();
}

/// Kernel Qualcomm: bawaan crash WCNSS/modem/ADSP mereset seluruh SoC, dan mode
/// unduh membuat HP tinggal hitam sesudah panic. Panggil sebelum radio dinyalakan.
/// Node yang tidak ada (SoC lain, QEMU) dilewati.
pub fn harden_soc() {
    let _ = fs::write("/sys/module/msm_poweroff/parameters/download_mode", "0");
    if let Ok(entries) = fs::read_dir("/sys/bus/msm_subsys/devices") {
        for ent in entries.flatten() {
            let _ = fs::write(ent.path().join("restart_level"), "related");
        }
    }
}

/// Tanpa rootfs, `/var/lib` hidup di RAM sehingga setup muncul lagi tiap boot.
/// Pasang folder dari partisi `cache` (atau userdata yang sudah ter-mount) di atasnya.
/// Hanya menambah folder `minios-state`; tidak memformat atau menghapus apa pun.
pub fn persist_state() {
    let base = if sys::mount_partition("cache", "/mnt/cache", "ext4") {
        "/mnt/cache"
    } else if is_mounted("/mnt/userdata") {
        "/mnt/userdata"
    } else {
        println!("[state] tidak ada partisi untuk menyimpan; pengaturan hilang saat mati.");
        return;
    };
    for (name, dst) in [
        ("os-ui", "/var/lib/os-ui"),
        ("minios", "/var/lib/minios"),
        // Jaringan Wi-Fi tersimpan.
        ("wpa_supplicant", "/etc/wpa_supplicant"),
    ] {
        let src = format!("{base}/minios-state/{name}");
        if fs::create_dir_all(&src).is_err() || fs::create_dir_all(dst).is_err() {
            continue;
        }
        if sys::bind_mount(&src, dst) {
            println!("[state] {dst} -> {src}");
        } else {
            println!("[state] gagal memasang {dst}");
        }
    }
}

/// Tulis ke log kernel supaya ikut terekam kotak hitam.
fn klog(line: &str) {
    println!("{line}");
    let _ = fs::write("/dev/kmsg", format!("{line}\n"));
}

/// Driver Pronto butuh berkas kalibrasi dan konfigurasi milik HP ini. Berkasnya ada
/// di partisi vendor atau persist, jadi disalin saat boot (tidak ikut didistribusikan).
pub fn wifi_firmware() {
    // ROM riva berbeda-beda menaruh vendor: partisi `vendor`, `cust`, atau di `system`.
    let vendor = ["vendor", "cust", "system"]
        .iter()
        .any(|part| {
            sys::mount_partition_ro(part, "/run/wlanvendor", "ext4") && {
                let found = ["", "vendor", "system/vendor"]
                    .iter()
                    .any(|d| Path::new("/run/wlanvendor").join(d).join("firmware/wlan/prima").is_dir());
                if !found {
                    sys::unmount("/run/wlanvendor");
                }
                found
            }
        });
    if !vendor {
        klog("[wifi-fw] folder firmware/wlan/prima tidak ditemukan di vendor/cust/system");
    }
    let dst = Path::new("/lib/firmware/wlan/prima");
    let _ = fs::create_dir_all(dst);
    let mut dirs = Vec::new();
    for root in ["/run/wlanvendor", "/run/wlanvendor/vendor", "/run/wlanvendor/system/vendor"] {
        for sub in ["firmware/wlan/prima", "etc/firmware/wlan/prima", "etc/wifi"] {
            dirs.push(format!("{root}/{sub}"));
        }
    }
    dirs.push("/mnt/vendor/persist".into());
    for name in ["WCNSS_qcom_wlan_nv.bin", "WCNSS_qcom_cfg.ini", "WCNSS_cfg.dat", "WCNSS_wlan_dictionary.dat"] {
        let target = dst.join(name);
        if target.is_file() {
            continue;
        }
        // Symlink absolut yang putus tidak lolos `is_file`, jadi kandidat berikutnya dicoba.
        let source = dirs.iter().map(|d| Path::new(d).join(name)).find(|p| p.is_file());
        match source {
            Some(p) if fs::copy(&p, &target).is_ok() => klog(&format!("[wifi-fw] {name} <- {}", p.display())),
            _ => klog(&format!("[wifi-fw] {name} TIDAK ADA")),
        }
    }
}

fn is_mounted(target: &str) -> bool {
    fs::read_to_string("/proc/mounts")
        .map_or(false, |m| m.lines().any(|l| l.split_whitespace().nth(1) == Some(target)))
}

/// Simpan log boot sebelumnya sebagai `blackbox-prev.log`, lalu rekam log kernel
/// boot ini tiap detik dengan `fsync`, supaya isinya ada walau HP mati mendadak.
pub fn start_blackbox() {
    let dir = Path::new("/var/lib/minios");
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let now = dir.join("blackbox.log");
    if now.exists() {
        let _ = fs::rename(&now, dir.join("blackbox-prev.log"));
    }
    save_pstore(dir);
    let dir = dir.to_path_buf();
    thread::spawn(move || {
        let mut buf = vec![0u8; 128 * 1024];
        for _ in 0..BLACKBOX_SECS {
            // 3 = SYSLOG_ACTION_READ_ALL: baca tanpa mengosongkan buffer kernel.
            let n = unsafe { klogctl(3, buf.as_mut_ptr(), buf.len() as i32) };
            let tmp = dir.join("blackbox.tmp");
            let written = fs::File::create(&tmp).and_then(|mut f| {
                writeln!(f, "uptime: {}", fs::read_to_string("/proc/uptime").unwrap_or_default().trim())?;
                f.write_all(&buf[..n.max(0) as usize])?;
                f.sync_all()
            });
            if written.is_ok() {
                let _ = fs::rename(&tmp, dir.join("blackbox.log"));
                unsafe { sync() };
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}

/// Log sisa reset sebelumnya dari ramoops, bila kernel dan DTB menyediakannya.
fn save_pstore(dir: &Path) {
    sys::mount_pstore();
    let Ok(entries) = fs::read_dir("/sys/fs/pstore") else { return };
    for ent in entries.flatten() {
        let name = format!("pstore-{}", ent.file_name().to_string_lossy());
        let _ = fs::copy(ent.path(), dir.join(name));
    }
}
