//! Sisi loop layar dari masukan: event milik shell dari thread sentuh, dan keadaan shell
//! yang dibaca thread itu untuk menentukan pemilik sentuhan berikutnya.

use std::io::Read;
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use os_ui::mini::MiniOs;
use os_ui::PointerEvent as UiPointerEvent;

use super::touch::{Lag, Route, Touch};
use crate::input::{InputManager, PointerEvent};
use crate::perf;
use crate::wl_compositor::Seat;

pub struct Input {
    from_thread: Receiver<PointerEvent>,
    bell: UnixStream,
    route: Arc<Route>,
    lag: Arc<Lag>,
    events: Vec<PointerEvent>,
    width: i32,
    nav_y: i32,
    last_touch_boost: Instant,
}

impl Input {
    pub fn open(width: u32, height: u32, nav_y: i32, seat: Option<Seat>) -> std::io::Result<Self> {
        let manager = InputManager::open_all();
        println!("[ui] Perangkat input terdeteksi: {}", manager.device_count());
        let (bell, ring) = UnixStream::pair()?;
        bell.set_nonblocking(true)?;
        ring.set_nonblocking(true)?;
        let (shell, from_thread) = channel();
        let (route, lag) = (Arc::<Route>::default(), Arc::<Lag>::default());
        Touch {
            manager,
            size: (width as i32, height as i32),
            nav_y,
            seat,
            route: route.clone(),
            lag: lag.clone(),
            shell,
            bell: ring,
        }
        .spawn();
        Ok(Self {
            from_thread,
            bell,
            route,
            lag,
            events: Vec::with_capacity(32),
            width: width as i32,
            nav_y,
            last_touch_boost: Instant::now() - Duration::from_secs(10),
        })
    }

    /// Berbunyi saat ada event untuk shell.
    pub fn bell_fd(&self) -> RawFd {
        self.bell.as_raw_fd()
    }

    /// Keterlambatan sentuhan sejak panggilan terakhir: (jumlah, rata-rata ms, terburuk ms).
    pub fn take_lag(&self) -> (u32, f32, f32) {
        self.lag.take()
    }

    /// Beri tahu thread sentuh siapa pemilik sentuhan berikutnya.
    pub fn publish(&self, os: &MiniOs) {
        self.route.to_app.store(os.android_gets_input(), Ordering::Release);
        self.route.shell_gesture.store(os.gesture_active(), Ordering::Release);
    }

    /// Jalankan semua event milik shell; `true` bila ada.
    pub fn dispatch(&mut self, os: &mut MiniOs) -> bool {
        while matches!(self.bell.read(&mut [0u8; 64]), Ok(n) if n > 0) {}
        self.events.clear();
        self.events.extend(self.from_thread.try_iter());
        coalesce(&mut self.events);
        for i in 0..self.events.len() {
            let ev = self.events[i];
            if matches!(
                ev,
                PointerEvent::Down { .. }
                    | PointerEvent::Move { .. }
                    | PointerEvent::TouchDown { .. }
                    | PointerEvent::TouchMove { .. }
            ) && self.last_touch_boost.elapsed() >= Duration::from_millis(250)
            {
                self.last_touch_boost = Instant::now();
                perf::boost_temporarily(1500);
            }
            let mapped = match ev {
                // Tekan singkat vs tahan (menu daya) diputuskan shell.
                PointerEvent::Key { code: 116, pressed } => {
                    println!("[input] KEY_POWER {}", if pressed { "down" } else { "up" });
                    os.power_key(pressed);
                    continue;
                }
                PointerEvent::Key { code: code @ (114 | 115), pressed } => {
                    if pressed {
                        // Volume saat layar mati ikut membangunkan (perilaku Android),
                        // sekaligus jalur bangun cadangan bila tombol power bermasalah.
                        if os.is_screen_off() {
                            os.power_key(true);
                            os.power_key(false);
                        }
                        os.volume_key(if code == 115 { 1 } else { -1 });
                    }
                    continue;
                }
                PointerEvent::Down { x, y } | PointerEvent::TouchDown { x, y, .. } => UiPointerEvent::Down { x, y },
                PointerEvent::Move { x, y } | PointerEvent::TouchMove { x, y, .. } => UiPointerEvent::Move { x, y },
                PointerEvent::Up { x, y } | PointerEvent::TouchUp { x, y, .. } => UiPointerEvent::Up { x, y },
                PointerEvent::HomeKey => {
                    os.handle_event(UiPointerEvent::Down { x: self.width / 2, y: self.nav_y + 30 });
                    UiPointerEvent::Up { x: self.width / 2, y: self.nav_y + 30 }
                }
                PointerEvent::TouchFrame
                | PointerEvent::Scroll { .. }
                | PointerEvent::Key { .. }
                | PointerEvent::EmergencyReboot => continue,
            };
            os.handle_event(mapped);
        }
        !self.events.is_empty()
    }
}

/// Gabungkan Move beruntun: shell hanya butuh posisi terakhir untuk satu gambar.
fn coalesce(events: &mut Vec<PointerEvent>) {
    events.dedup_by(|new, kept| {
        let same = matches!(
            (&*kept, &*new),
            (PointerEvent::Move { .. }, PointerEvent::Move { .. })
                | (PointerEvent::TouchMove { .. }, PointerEvent::TouchMove { .. })
        );
        if same {
            *kept = *new;
        }
        same
    });
}
