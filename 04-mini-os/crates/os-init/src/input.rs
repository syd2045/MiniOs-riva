//! Pembaca input sentuh, mouse/trackpad (ABS + REL + wheel), dan keyboard (`/dev/input/event*`)
//! untuk QEMU dan perangkat fisik.

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::raw::{c_int, c_ulong};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, RawFd};
use std::time::Instant;

const O_NONBLOCK: c_int = 0o4000;
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;

const SYN_REPORT: u16 = 0x00;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const REL_WHEEL: u16 = 0x08;
const REL_WHEEL_HI_RES: u16 = 0x0b;

const KEY_F1: u16 = 59;
const KEY_HOME: u16 = 102;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_LEFTMETA: u16 = 125;
const BTN_LEFT: u16 = 0x110;
const BTN_TOUCH: u16 = 0x14A;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

const EVIOCGABS_X: c_ulong = 0x8018_4540;
const EVIOCGABS_Y: c_ulong = 0x8018_4541;
const EVIOCGABS_MT_SLOT: c_ulong = 0x8018_456f;
const EVIOCGABS_MT_X: c_ulong = 0x8018_4575;
const EVIOCGABS_MT_Y: c_ulong = 0x8018_4576;
const EVIOCGABS_MT_TRACKING_ID: c_ulong = 0x8018_4579;

/// `EVIOCSCLOCKID`: tanpa ini stempel memakai jam dinding yang bisa melompat.
const EVIOCSCLOCKID: c_ulong = 0x4004_45a0;
const CLOCK_MONOTONIC: c_int = 1;

extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

#[repr(C)]
#[derive(Default)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawInputEvent {
    tv_sec: i64,
    tv_usec: i64,
    ev_type: u16,
    code: u16,
    value: i32,
}

#[derive(Debug, Clone, Copy)]
pub enum PointerEvent {
    Down { x: i32, y: i32 },
    Move { x: i32, y: i32 },
    Up { x: i32, y: i32 },
    TouchDown { id: i32, x: i32, y: i32 },
    TouchMove { id: i32, x: i32, y: i32 },
    TouchUp { id: i32, x: i32, y: i32 },
    TouchFrame,
    Scroll { value120: i32, discrete: i32 },
    Key { code: u16, pressed: bool },
    HomeKey,
    EmergencyReboot,
}

/// Event dan waktu kernel mencatatnya (CLOCK_MONOTONIC, mikrodetik).
pub type Timed = (u64, PointerEvent);

#[derive(Clone, Copy, Default)]
struct TouchSlot {
    active: bool,
    raw_x: i32,
    raw_y: i32,
    moved: bool,
    pending_down: bool,
    pending_up: bool,
}

struct InputDevice {
    file: File,
    path: String,
    has_abs: bool,
    has_mt_slot: bool,
    cur_slot: usize,
    slots: Vec<TouchSlot>,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    cur_x: i32,
    cur_y: i32,
    rel_dx: i32,
    rel_dy: i32,
    wheel_dy: i32,
    wheel_hi_res: i32,
    pressed: bool,
    moved_since_sync: bool,
    pending_down: bool,
    pending_up: bool,
    vol_down_count: u8,
    vol_down_last: Option<Instant>,
}

impl InputDevice {
    fn open(path: &str) -> Option<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(O_NONBLOCK)
            .open(path)
            .ok()?;

        let fd = file.as_raw_fd();
        unsafe { ioctl(fd, EVIOCSCLOCKID, &CLOCK_MONOTONIC) };
        let (min_x, max_x, ok_x) = read_abs_range(fd, EVIOCGABS_X, EVIOCGABS_MT_X);
        let (min_y, max_y, ok_y) = read_abs_range(fd, EVIOCGABS_Y, EVIOCGABS_MT_Y);
        let has_abs = ok_x && ok_y;

        // Auto-detect kemampuan jumlah jari touchscreen dari kernel (ABS_MT_SLOT).
        let (has_mt_slot, slot_count) = read_mt_slot_count(fd, has_abs);
        if has_mt_slot {
            println!("[input] {}: multi-touch Protocol B terdeteksi ({} jari)", path, slot_count);
        }

        Some(Self {
            file,
            path: path.to_string(),
            has_abs,
            has_mt_slot,
            cur_slot: 0,
            slots: vec![TouchSlot::default(); slot_count],
            min_x,
            max_x,
            min_y,
            max_y,
            cur_x: (min_x + max_x) / 2,
            cur_y: (min_y + max_y) / 2,
            rel_dx: 0,
            rel_dy: 0,
            wheel_dy: 0,
            wheel_hi_res: 0,
            pressed: false,
            moved_since_sync: false,
            pending_down: false,
            pending_up: false,
            vol_down_count: 0,
            vol_down_last: None,
        })
    }

    fn poll_events(
        &mut self,
        screen_w: i32,
        screen_h: i32,
        cursor: &mut (i32, i32),
        out: &mut Vec<Timed>,
    ) {
        let mut buf = [0u8; std::mem::size_of::<RawInputEvent>()];

        while self.file.read_exact(&mut buf).is_ok() {
            let ev: RawInputEvent = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const _) };
            let at = ev.tv_sec as u64 * 1_000_000 + ev.tv_usec as u64;
            match ev.ev_type {
                EV_ABS => match ev.code {
                    ABS_MT_SLOT if self.has_mt_slot => {
                        let idx = ev.value.max(0) as usize;
                        // Jika driver melaporkan slot melebihi tebakan awal, perluas otomatis tanpa batas keras.
                        if idx >= self.slots.len() && idx < 64 {
                            self.slots.resize(idx + 1, TouchSlot::default());
                        }
                        self.cur_slot = idx.min(self.slots.len().saturating_sub(1));
                    }
                    ABS_MT_TRACKING_ID if self.has_mt_slot => {
                        if let Some(s) = self.slots.get_mut(self.cur_slot) {
                            if ev.value >= 0 {
                                if !s.active {
                                    s.active = true;
                                    s.pending_down = true;
                                }
                            } else if s.active {
                                s.pending_up = true;
                            }
                        }
                    }
                    ABS_MT_POSITION_X if self.has_mt_slot => {
                        if let Some(s) = self.slots.get_mut(self.cur_slot) {
                            s.raw_x = ev.value;
                            s.moved = true;
                        }
                        self.cur_x = ev.value;
                        self.moved_since_sync = true;
                    }
                    ABS_MT_POSITION_Y if self.has_mt_slot => {
                        if let Some(s) = self.slots.get_mut(self.cur_slot) {
                            s.raw_y = ev.value;
                            s.moved = true;
                        }
                        self.cur_y = ev.value;
                        self.moved_since_sync = true;
                    }
                    ABS_X | ABS_MT_POSITION_X => {
                        self.cur_x = ev.value;
                        self.moved_since_sync = true;
                    }
                    ABS_Y | ABS_MT_POSITION_Y => {
                        self.cur_y = ev.value;
                        self.moved_since_sync = true;
                    }
                    _ => {}
                },
                EV_REL => match ev.code {
                    REL_X => {
                        self.rel_dx += ev.value;
                        self.moved_since_sync = true;
                    }
                    REL_Y => {
                        self.rel_dy += ev.value;
                        self.moved_since_sync = true;
                    }
                    REL_WHEEL => {
                        self.wheel_dy += ev.value;
                    }
                    REL_WHEEL_HI_RES => {
                        self.wheel_hi_res += ev.value;
                    }
                    _ => {}
                },
                EV_KEY => {
                    if ev.code == KEY_VOLUMEDOWN && ev.value == 1 {
                        let now = Instant::now();
                        let within = self
                            .vol_down_last
                            .map(|t| now.duration_since(t).as_secs_f32() <= 0.5)
                            .unwrap_or(false);
                        self.vol_down_count = if within { self.vol_down_count + 1 } else { 1 };
                        self.vol_down_last = Some(now);
                        if self.vol_down_count >= 5 {
                            out.push((at, PointerEvent::EmergencyReboot));
                        }
                        out.push((at, PointerEvent::Key { code: ev.code, pressed: true }));
                    } else if (ev.code == KEY_F1 || ev.code == KEY_HOME || ev.code == KEY_LEFTMETA)
                        && ev.value == 1
                    {
                        out.push((at, PointerEvent::HomeKey));
                    } else if (ev.code == BTN_LEFT || ev.code == BTN_TOUCH) && !self.has_mt_slot {
                        if ev.value == 1 && !self.pressed {
                            self.pressed = true;
                            self.pending_down = true;
                        } else if ev.value == 0 && self.pressed {
                            self.pressed = false;
                            self.pending_up = true;
                        }
                    } else if ev.code < 0x100 && (ev.value == 0 || ev.value == 1) {
                        // Teruskan semua tombol keyboard fisik (press/release)
                        out.push((at, PointerEvent::Key {
                            code: ev.code,
                            pressed: ev.value == 1,
                        }));
                    }
                }
                EV_SYN if ev.code == SYN_REPORT => {
                    if self.has_mt_slot {
                        let mut emitted = false;
                        for (id, s) in self.slots.iter_mut().enumerate() {
                            let sx = scale_coord(s.raw_x, self.min_x, self.max_x, screen_w);
                            let sy = scale_coord(s.raw_y, self.min_y, self.max_y, screen_h);
                            if s.pending_down {
                                s.pending_down = false;
                                s.moved = false;
                                *cursor = (sx, sy);
                                out.push((at, PointerEvent::TouchDown { id: id as i32, x: sx, y: sy }));
                                emitted = true;
                            } else if s.active && s.moved {
                                s.moved = false;
                                *cursor = (sx, sy);
                                out.push((at, PointerEvent::TouchMove { id: id as i32, x: sx, y: sy }));
                                emitted = true;
                            }
                            if s.pending_up {
                                s.pending_up = false;
                                s.active = false;
                                s.moved = false;
                                out.push((at, PointerEvent::TouchUp { id: id as i32, x: sx, y: sy }));
                                emitted = true;
                            }
                        }
                        if emitted {
                            out.push((at, PointerEvent::TouchFrame));
                        }
                        self.moved_since_sync = false;
                        continue;
                    }
                    if self.has_abs && self.moved_since_sync {
                        cursor.0 = scale_coord(self.cur_x, self.min_x, self.max_x, screen_w);
                        cursor.1 = scale_coord(self.cur_y, self.min_y, self.max_y, screen_h);
                    } else if self.rel_dx != 0 || self.rel_dy != 0 {
                        cursor.0 = (cursor.0 + self.rel_dx).clamp(0, screen_w - 1);
                        cursor.1 = (cursor.1 + self.rel_dy).clamp(0, screen_h - 1);
                        self.rel_dx = 0;
                        self.rel_dy = 0;
                    }
                    let (x, y) = *cursor;

                    if self.pending_down {
                        self.pending_down = false;
                        out.push((at, PointerEvent::Down { x, y }));
                    } else if self.moved_since_sync {
                        // Kirim Move termasuk saat hover (tidak ditekan) agar pointer sinkron.
                        out.push((at, PointerEvent::Move { x, y }));
                    }

                    if self.pending_up {
                        self.pending_up = false;
                        out.push((at, PointerEvent::Up { x, y }));
                    }

                    if self.wheel_hi_res != 0 {
                        out.push((at, PointerEvent::Scroll {
                            value120: self.wheel_hi_res,
                            discrete: self.wheel_dy,
                        }));
                        self.wheel_hi_res = 0;
                        self.wheel_dy = 0;
                    } else if self.wheel_dy != 0 {
                        out.push((at, PointerEvent::Scroll {
                            value120: self.wheel_dy.saturating_mul(120),
                            discrete: self.wheel_dy,
                        }));
                        self.wheel_dy = 0;
                    }
                    self.moved_since_sync = false;
                }
                _ => {}
            }
        }
    }
}

fn read_mt_slot_count(fd: c_int, has_abs: bool) -> (bool, usize) {
    if !has_abs {
        return (false, 0);
    }
    let mut slot_info = InputAbsInfo::default();
    let has_slot = unsafe { ioctl(fd, EVIOCGABS_MT_SLOT, &mut slot_info) } == 0
        && slot_info.maximum > slot_info.minimum;
    if has_slot {
        let count = (slot_info.maximum - slot_info.minimum + 1).clamp(1, 64) as usize;
        return (true, count);
    }
    // Sebagian driver tidak mengisi max ABS_MT_SLOT tapi tetap punya ABS_MT_TRACKING_ID.
    let mut tid_info = InputAbsInfo::default();
    let has_tid = unsafe { ioctl(fd, EVIOCGABS_MT_TRACKING_ID, &mut tid_info) } == 0
        && tid_info.maximum > tid_info.minimum;
    if has_tid {
        return (true, 10);
    }
    (false, 0)
}

fn read_abs_range(fd: c_int, primary: c_ulong, fallback_mt: c_ulong) -> (i32, i32, bool) {
    let mut info = InputAbsInfo::default();
    if unsafe { ioctl(fd, primary, &mut info) } == 0 && info.maximum > info.minimum {
        return (info.minimum, info.maximum, true);
    }
    if unsafe { ioctl(fd, fallback_mt, &mut info) } == 0 && info.maximum > info.minimum {
        return (info.minimum, info.maximum, true);
    }
    (0, 32767, false)
}

fn scale_coord(val: i32, min: i32, max: i32, screen: i32) -> i32 {
    if max <= min || screen <= 0 {
        return 0;
    }
    let clamped = val.clamp(min, max) - min;
    let span = (max - min) as i64;
    ((clamped as i64 * (screen as i64 - 1)) / span) as i32
}

pub struct InputManager {
    devices: Vec<InputDevice>,
    cursor: (i32, i32),
}

impl InputManager {
    pub fn open_all() -> Self {
        let mut manager = Self { devices: Vec::new(), cursor: (360, 640) };
        manager.open_new();
        manager
    }

    /// Buka perangkat `event*` yang belum terbuka (hotplug / registrasi driver
    /// telat, mis. tombol power qpnp pada kernel tanpa devtmpfs). Dipanggil
    /// berkala thread sentuh saat `poll` timeout; mengembalikan jumlah baru.
    pub fn open_new(&mut self) -> usize {
        let mut added = 0;
        if let Ok(entries) = fs::read_dir("/dev/input") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if !name_str.starts_with("event") {
                    continue;
                }
                let path = format!("/dev/input/{}", name_str);
                if self.devices.iter().any(|d| d.path == path) {
                    continue;
                }
                if let Some(dev) = InputDevice::open(&path) {
                    println!("[input] perangkat baru terbuka: {}", path);
                    self.devices.push(dev);
                    added += 1;
                }
            }
        }
        added
    }

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    /// Lepas perangkat yang sudah dicabut.
    pub fn close(&mut self, fd: RawFd) {
        self.devices.retain(|d| d.file.as_raw_fd() != fd);
    }

    pub fn collect_fds(&self, out: &mut Vec<RawFd>) {
        for dev in &self.devices {
            out.push(dev.file.as_raw_fd());
        }
    }

    pub fn poll_events(&mut self, screen_w: i32, screen_h: i32, out: &mut Vec<Timed>) {
        out.clear();
        for dev in &mut self.devices {
            dev.poll_events(screen_w, screen_h, &mut self.cursor, out);
        }
    }
}
