//! Thread masukan: membaca evdev, memutuskan pemilik tiap sentuhan, lalu langsung
//! mengirimnya ke app Android atau menitipkannya ke loop layar untuk shell.
//!
//! Thread ini tidak pernah menunggu gambar. Pemilik sentuhan ditetapkan saat jari turun
//! dan berlaku sampai jari diangkat.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::wait::{poll, PollFd, POLLIN};
use crate::android::AndroidInput;
use crate::input::{InputManager, PointerEvent, Timed};
use crate::sys;
use crate::wl_compositor::{now_us, Seat};

/// Keadaan shell yang menentukan tujuan sentuhan baru; ditulis loop layar.
#[derive(Default)]
pub struct Route {
    /// App Android di depan dan tidak tertutup lembar shell.
    pub to_app: AtomicBool,
    /// Shell sedang memegang gestur, jadi hover tidak diteruskan.
    pub shell_gesture: AtomicBool,
}

/// Jeda dari stempel kernel sampai paket dikirim, dalam mikrodetik.
#[derive(Default)]
pub struct Lag {
    count: AtomicU32,
    sum: AtomicU32,
    worst: AtomicU32,
}

impl Lag {
    fn note(&self, us: u32) {
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum.fetch_add(us, Ordering::Relaxed);
        self.worst.fetch_max(us, Ordering::Relaxed);
    }

    /// (jumlah, rata-rata ms, terburuk ms) sejak panggilan terakhir.
    pub fn take(&self) -> (u32, f32, f32) {
        let take = |a: &AtomicU32| a.swap(0, Ordering::Relaxed);
        let (n, sum, worst) = (take(&self.count), take(&self.sum), take(&self.worst));
        (n, sum as f32 / 1000.0 / n.max(1) as f32, worst as f32 / 1000.0)
    }
}

/// Aturan tujuan, tanpa I/O perangkat.
struct Router {
    android: AndroidInput,
    /// Jari pertama atau pointer sedang dipegang shell.
    shell_holds: bool,
}

impl Router {
    /// Kirim ke app bila miliknya; selain itu kembalikan untuk shell.
    fn route(&mut self, (at, ev): Timed, route: &Route, seat: Option<&Seat>) -> Option<PointerEvent> {
        use PointerEvent::*;
        let to_app = route.to_app.load(Ordering::Acquire);
        let shell_only = matches!(ev, Key { code: 114..=116, .. } | HomeKey);
        // Yang sudah turun di app tetap milik app walau shell baru saja membuka lembar.
        let held = match ev {
            TouchMove { .. } | TouchUp { .. } | TouchFrame => true,
            Move { .. } | Up { .. } => self.android.holds_pointer(),
            _ => false,
        };
        if !shell_only && (to_app || held) {
            let hover = to_app && !route.shell_gesture.load(Ordering::Acquire);
            if self.android.handle(ev, (at / 1000) as u32, seat, hover) {
                return None;
            }
        }
        // Shell hanya memakai jari pertama, dan hanya bila jari itu turun di shell.
        let for_shell = match ev {
            Down { .. } | TouchDown { id: 0, .. } => {
                self.shell_holds = true;
                true
            }
            TouchMove { id: 0, .. } => self.shell_holds,
            Up { .. } | TouchUp { id: 0, .. } => std::mem::take(&mut self.shell_holds),
            Move { .. } => true,
            Key { .. } | HomeKey => shell_only,
            _ => false,
        };
        for_shell.then_some(ev)
    }
}

pub struct Touch {
    pub manager: InputManager,
    pub size: (i32, i32),
    pub nav_y: i32,
    pub seat: Option<Seat>,
    pub route: Arc<Route>,
    pub lag: Arc<Lag>,
    pub shell: Sender<PointerEvent>,
    /// Membangunkan loop layar.
    pub bell: UnixStream,
}

impl Touch {
    pub fn spawn(self) {
        thread::Builder::new().name("sentuh".into()).spawn(move || self.run()).expect("thread sentuh");
    }

    fn run(mut self) {
        if !sys::realtime(sys::PRIO_TOUCH) {
            println!("[ui] Thread sentuh tanpa prioritas waktu nyata.");
        }
        let mut router = Router { android: AndroidInput::new(self.size.0, self.nav_y), shell_holds: false };
        let mut events: Vec<Timed> = Vec::with_capacity(64);
        loop {
            let mut fds = Vec::with_capacity(8);
            self.manager.collect_fds(&mut fds);
            if fds.is_empty() {
                self.manager.open_new();
                thread::sleep(Duration::from_secs(1));
                continue;
            }
            let mut pfds: Vec<PollFd> = fds.iter().map(|&fd| PollFd { fd, events: POLLIN, revents: 0 }).collect();
            // Timeout 1 dtk (bukan -1) agar perangkat yang terdaftar belakangan —
            // mis. event tombol power qpnp pada kernel tanpa devtmpfs — tetap terbuka.
            let ret = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), 1000) };
            if ret == 0 {
                self.manager.open_new();
                continue;
            }
            self.manager.poll_events(self.size.0, self.size.1, &mut events);
            // Perangkat yang dicabut akan membangunkan `poll` tanpa henti.
            for p in pfds.iter().filter(|p| p.revents & !POLLIN != 0) {
                self.manager.close(p.fd);
            }
            let mut for_shell = false;
            for &timed in &events {
                if matches!(timed.1, PointerEvent::EmergencyReboot) {
                    sys::system_reboot();
                    continue;
                }
                if let Some(ev) = router.route(timed, &self.route, self.seat.as_ref()) {
                    if self.shell.send(ev).is_err() {
                        return;
                    }
                    for_shell = true;
                }
            }
            if let Some(seat) = &self.seat {
                seat.flush();
            }
            if for_shell {
                // Penuh berarti loop layar memang sudah dibangunkan.
                let _ = self.bell.write(&[1]);
            }
            let now = now_us();
            for (at, _) in events.iter().filter(|(_, ev)| matches!(ev, PointerEvent::TouchFrame)) {
                self.lag.note(now.saturating_sub(*at).min(10_000_000) as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wl_compositor::testing::{sent, seat_with_app};

    fn setup() -> (Router, Route, Seat, UnixStream) {
        let (seat, app) = seat_with_app();
        let route = Route::default();
        route.to_app.store(true, Ordering::Release);
        (Router { android: AndroidInput::new(720, 1200), shell_holds: false }, route, seat, app)
    }

    fn feed(r: &mut Router, route: &Route, seat: &Seat, evs: &[(u64, PointerEvent)]) -> usize {
        let n = evs.iter().filter(|&&e| r.route(e, route, Some(seat)).is_some()).count();
        seat.flush();
        n
    }

    use PointerEvent::{TouchDown, TouchFrame, TouchMove, TouchUp};

    #[test]
    fn app_touch_keeps_every_point_with_kernel_time() {
        let (mut r, route, seat, mut app) = setup();
        let mut evs = vec![(1_000_000, TouchDown { id: 0, x: 300, y: 600 }), (1_000_000, TouchFrame)];
        for i in 1..=5u64 {
            let at = 1_000_000 + i * 13_000;
            evs.push((at, TouchMove { id: 0, x: 300, y: 600 - i as i32 * 20 }));
            evs.push((at, TouchFrame));
        }
        evs.push((1_080_000, TouchUp { id: 0, x: 300, y: 500 }));
        evs.push((1_080_000, TouchFrame));
        assert_eq!(feed(&mut r, &route, &seat, &evs), 0);
        let got = sent(&mut app);
        let times: Vec<u32> = got.iter().filter(|m| m.0 == 2).map(|m| m.1[0]).collect();
        assert_eq!(times, [1013, 1026, 1039, 1052, 1065]);
        assert_eq!(got.iter().filter(|m| m.0 == 1).count(), 1, "satu kali angkat");
    }

    #[test]
    fn touch_stays_with_its_owner_when_the_shell_opens_something() {
        let (mut r, route, seat, mut app) = setup();
        feed(&mut r, &route, &seat, &[(0, TouchDown { id: 0, x: 300, y: 600 }), (0, TouchFrame)]);
        route.to_app.store(false, Ordering::Release);
        let evs = [
            (1, TouchMove { id: 0, x: 300, y: 500 }),
            (1, TouchFrame),
            (2, TouchUp { id: 0, x: 300, y: 500 }),
            (2, TouchFrame),
        ];
        assert_eq!(feed(&mut r, &route, &seat, &evs), 0, "shell tidak menerima sentuhan setengah jalan");
        assert_eq!(sent(&mut app).iter().filter(|m| m.0 == 1).count(), 1, "app tetap menerima angkat jari");
        // Jari berikutnya milik shell, dan tetap begitu walau app kembali ke depan.
        assert_eq!(feed(&mut r, &route, &seat, &[(3, TouchDown { id: 0, x: 300, y: 600 })]), 1);
        route.to_app.store(true, Ordering::Release);
        let evs = [(4, TouchMove { id: 0, x: 300, y: 500 }), (5, TouchUp { id: 0, x: 300, y: 500 })];
        assert_eq!(feed(&mut r, &route, &seat, &evs), 2);
        assert!(sent(&mut app).is_empty());
    }

    #[test]
    fn hardware_keys_always_go_to_the_shell() {
        let (mut r, route, seat, _app) = setup();
        for code in 114..=116 {
            assert_eq!(feed(&mut r, &route, &seat, &[(0, PointerEvent::Key { code, pressed: true })]), 1);
        }
        assert_eq!(feed(&mut r, &route, &seat, &[(0, PointerEvent::Key { code: 30, pressed: true })]), 0);
    }
}
