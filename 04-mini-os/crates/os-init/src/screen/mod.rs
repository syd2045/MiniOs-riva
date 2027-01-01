//! Loop layar di atas `/dev/fb0`: MiniOs, app Android (lewat compositor Wayland bawaan),
//! dan jalur gambarnya. Tiap putaran: masukan, sinkron app, frame app, permintaan shell,
//! lalu tampilkan lewat GPU (normal) atau CPU (darurat).

mod cpu;
mod diag;
mod gpu;
mod input;
mod touch;
mod wait;

use std::thread;
use std::time::{Duration, Instant};

use os_ui::canvas::Backbuffer;
use os_ui::mini::{MiniOs, NAV_H, STATUS_H};
use os_ui::SystemAction;

use crate::android::{Session, View};
use crate::dockdroid;
use crate::fb_device::FbDevice;
use crate::sys;
use crate::wl_compositor::EmbeddedCompositor;

pub fn start_interactive_ui(target_label: &'static str) -> Result<(u32, u32), String> {
    if std::fs::read_to_string("/proc/cmdline")
        .map_or(false, |c| c.contains("dockdroid=gpu"))
    {
        return Err("mode GPU (Weston DRM/GL aktif — lewati framebuffer CPU)".to_string());
    }
    for _ in 0..30 {
        if std::path::Path::new("/dev/fb0").exists()
            || std::path::Path::new("/dev/graphics/fb0").exists()
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    let fb = FbDevice::open().ok();
    let device = os_hal::device::Device::get().clone();
    let (panel_w, panel_h) = match &fb {
        Some(f) => (f.width, f.height),
        None => os_hal::device::panel_size().ok_or_else(|| "ukuran panel tidak tersedia (/dev/fb0 maupun DRM)".to_string())?,
    };
    // Seluruh UI dan input memakai ukuran kanvas; compositor yang menskalakan ke panel.
    let (width, height) = device.canvas(panel_w, panel_h);
    println!("[ui] perangkat {}, kanvas {width}x{height}", device.name);
    if let Some(ref f) = fb {
        println!(
            "[ui] fb0 {}x{} stride={} bpp={} double_buffer={}",
            f.width, f.height, f.stride, f.bpp, f.has_double_buffer()
        );
    } else {
        println!("[ui] tanpa /dev/fb0: berjalan lewat jalur GPU/DRM ({}x{})", panel_w, panel_h);
    }
    let nav_y = height as i32 - NAV_H;
    let compositor = bind_compositor(width, height);
    let input = input::Input::open(width, height, nav_y, compositor.as_ref().map(|c| c.seat()))
        .map_err(|e| format!("thread sentuh: {e}"))?;

    // Opsi B: siapkan Rust IPC /run/dockdroid/ctl lalu mulai pre-boot DockDroid (0 ms delay, 0 Python).
    // Keep-warm aktif agar semua app Android respons instan tanpa freeze/thaw delay cgroup.
    dockdroid::set_keep_warm(true);
    dockdroid::init_ctl_server();
    println!("[ui] DockDroid pre-boot + keep-warm aktif (instan untuk semua app).");
    dockdroid::spawn_preboot();
    sys::spawn_wifi_autostart();

    thread::spawn(move || {
        let os = MiniOs::new(width as i32, height as i32, target_label);
        let gpu = gpu::GpuPath::new(device, (width, height));
        Screen {
            bb: Backbuffer::new(width, height),
            os,
            input,
            compositor,
            session: Session::new(nav_y),
            gpu,
            cpu: fb.map(cpu::CpuPath::new),
            diag: diag::Diag::new(),
            next_deadline: None,
            ahead: false,
            was_off: false,
        }
        .run()
    });

    Ok((width, height))
}

/// Compositor Wayland bawaan untuk app Android, di /run/user/0/wayland-1.
fn bind_compositor(width: u32, height: u32) -> Option<EmbeddedCompositor> {
    let _ = std::fs::create_dir_all("/run/user/0/pulse");
    let _ = std::fs::OpenOptions::new().create(true).write(true).open("/run/user/0/pulse/native");
    let vp_h = height.saturating_sub((STATUS_H + NAV_H) as u32).max(200);
    match EmbeddedCompositor::bind("/run/user/0/wayland-1", width, vp_h) {
        Ok(c) => {
            println!("[ui] Pure-Rust Wayland Compositor aktif di /run/user/0/wayland-1 ({}x{}, 0 Weston!).", width, vp_h);
            Some(c)
        }
        Err(e) => {
            println!("[ui] Warning: gagal bind Wayland compositor: {}", e);
            None
        }
    }
}

struct Screen {
    bb: Backbuffer,
    os: MiniOs,
    input: input::Input,
    compositor: Option<EmbeddedCompositor>,
    session: Session,
    gpu: gpu::GpuPath,
    cpu: Option<cpu::CpuPath>,
    diag: diag::Diag,
    next_deadline: Option<Instant>,
    /// Loop ini sedang didahulukan dari app.
    ahead: bool,
    /// Keadaan layar putaran lalu, untuk mendeteksi transisi bangun.
    was_off: bool,
}

impl Screen {
    fn run(mut self) -> ! {
        loop {
            self.frame();
        }
    }

    fn frame(&mut self) {
        let start = Instant::now();
        let mut marks = diag::Marks::new(start);
        let mut repaint = false;
        dockdroid::poll_ctl();
        for (pkg, title, body) in dockdroid::take_notifications() {
            self.os.push_android_notification(&pkg, &title, &body);
            repaint = true;
        }
        if let Some(show) = dockdroid::take_ime_state() {
            self.os.set_android_ime(show);
            repaint = true;
        }
        repaint |= self.gpu.poll();
        self.os.dockdroid_ready = dockdroid::is_ready();
        if dockdroid::take_clear_loading() {
            self.os.clear_android_launching();
            repaint = true;
        }

        // Sentuhan untuk app sudah dikirim thread sentuh; di sini hanya milik shell.
        let touched = self.input.dispatch(&mut self.os);
        self.input.publish(&self.os);
        if let Some(seat) = self.compositor.as_ref().map(|c| c.seat()) {
            for ev in self.os.take_android_ime_events() {
                match ev {
                    os_ui::mini::AndroidImeEvent::Char(c) => { let _ = seat.send_ascii_char(c); }
                    os_ui::mini::AndroidImeEvent::Backspace => {
                        seat.send_key(14, true); // KEY_BACKSPACE
                        seat.send_key(14, false);
                    }
                    os_ui::mini::AndroidImeEvent::Enter => {
                        seat.send_key(28, true); // KEY_ENTER
                        seat.send_key(28, false);
                    }
                }
            }
        }
        // Sesudah masukan: sentuhan yang menyalakan layar juga mencairkan Android sebelum frame ini.
        dockdroid::follow_screen(self.os.is_screen_off());
        marks.push("input");

        // Satu keadaan layar untuk putaran ini.
        let view = View::of(&self.os);
        // Hanya selama app di depan: di layar OS satu gambar bisa lama dan tidak ada saingannya.
        let ahead = view != View::Shell;
        if ahead != self.ahead {
            self.ahead = ahead;
            sys::realtime(if ahead { sys::PRIO_DISPLAY } else { 0 });
        }
        let sync = self.session.sync(view, &mut self.os, self.compositor.as_mut(), &self.bb, self.gpu.app_active());
        if sync.resync {
            if let Some(ref mut c) = self.cpu {
                c.invalidate();
            }
        }
        repaint |= sync.repaint;
        marks.push("sinkron");

        let app = self.session.take_frames(
            view,
            &mut self.os,
            self.compositor.as_mut(),
            &mut self.bb,
            self.gpu.client(),
            repaint,
        );
        marks.push("wayland+salin");

        match self.os.take_system_action() {
            SystemAction::Reboot => sys::system_reboot(),
            SystemAction::Poweroff => sys::system_poweroff(),
            SystemAction::None => {}
        }
        repaint |= crate::android::handle_requests(&mut self.os);
        marks.push("aksi");

        let dirty = self.os.tick() || repaint || app.under_shell;
        marks.push("tick");
        self.input.publish(&self.os);
        // Dibaca ulang: tick bisa membuka atau menutup sesuatu di atas app.
        let covered = View::of(&self.os) == View::AppCovered;
        // Transisi layar mati -> menyala: panel mungkin ikut ter-blank kernel
        // (fbcon/MDP), jadi unblank FB + pulihkan backlight di sini, bukan hanya
        // mengandalkan perintah HwService dari UI.
        let off_now = self.os.is_screen_off();
        if self.was_off && !off_now {
            println!("[ui] layar bangun: unblank panel + pulihkan backlight");
            if let Some(ref mut c) = self.cpu {
                c.unblank();
                c.invalidate();
            }
            let _ = os_hal::power::set_brightness_pct(self.os.brightness_pct());
        }
        self.was_off = off_now;
        // Penanda untuk Settings > About: dihitung dari frame yang benar-benar tampil.
        self.os.renderer = self.gpu.label();

        let turn = Turn { view, covered, dirty, repaint, touched, app };
        // Selama GPU hidup, hanya server GPU yang memegang layar, juga saat app Android di depan.
        if self.gpu.present(&turn, &mut self.os, &mut self.bb, self.compositor.as_mut(), &mut self.session) {
            if let Some(ref mut c) = self.cpu {
                c.invalidate();
            }
        } else if let Some(ref mut c) = self.cpu {
            c.present(&turn, &mut self.os, &mut self.bb, self.compositor.as_mut(), &mut self.session);
        }
        marks.push("tampil");

        self.diag.record(&marks, view, turn.app.committed, &self.os, self.compositor.as_ref(), &self.input);

        // Tidur sampai ada sentuhan atau frame Android, selaras dengan irama refresh 60 Hz (16.667 ms).
        let now = Instant::now();
        let deadline = if dirty || turn.app.dirty_rows.is_some() {
            const FRAME_US: Duration = Duration::from_micros(16_667);
            let next = match self.next_deadline {
                Some(d) if d + FRAME_US > now => d + FRAME_US,
                _ => now + FRAME_US,
            };
            self.next_deadline = Some(next);
            next.max(now)
        } else {
            self.next_deadline = None;
            // Layar mati: sentuhan dan tombol tetap membangunkan `poll` seketika.
            start + Duration::from_millis(if self.os.is_screen_off() { 500 } else { 40 })
        };
        wait::wait(&self.input, self.compositor.as_ref(), deadline);
    }
}

/// Hasil satu putaran yang dibutuhkan jalur gambar.
struct Turn {
    view: View,
    /// Shell sedang menggambar di atas app (sesudah `tick`).
    covered: bool,
    dirty: bool,
    repaint: bool,
    touched: bool,
    app: crate::android::Frames,
}
