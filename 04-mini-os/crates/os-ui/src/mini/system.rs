//! Jam/tanggal lokal dan penyimpanan preferensi.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use mini_ui_kit::{FluentAccent, IconMode, SpeedMode, StrokeWeight, ThemeMode, TileStyle, WallpaperStyle};

use super::pin::PinHash;
use super::state::Alarm;
use super::state::{MiniAppId, MiniPrefs, TaskEntry, TileItem, TileSize};

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn epoch_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Hari sejak 1970-01-01 -> (tahun, bulan 1..12, tanggal) — algoritma "civil from days".
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((i64::from(m) + 9) % 12) + 2) / 5 + i64::from(d) - 1;
    y.div_euclid(400) * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub struct Now {
    pub time: String,
    pub date: String,
    pub greeting: &'static str,
}

pub fn now_local(tz_hours: i32, h24: bool) -> Now {
    format_at(epoch_secs(), tz_hours, h24)
}

pub fn format_at(utc: u64, tz_hours: i32, h24: bool) -> Now {
    let local = utc as i64 + i64::from(tz_hours) * 3600;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (h, m) = (secs / 3600, (secs / 60) % 60);
    let (_, month, day) = civil_from_days(days);
    let time = if h24 {
        format!("{h:02}:{m:02}")
    } else {
        let h12 = match h % 12 { 0 => 12, v => v };
        format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
    };
    // 1970-01-01 adalah hari Kamis (index 4).
    let dow = DAYS[(days + 4).rem_euclid(7) as usize];
    let greeting = if h < 12 { "Good morning" } else if h < 18 { "Good afternoon" } else { "Good evening" };
    Now { time, date: format!("{dow}, {} {day}", MONTHS[(month - 1) as usize]), greeting }
}

/// Semua data yang bertahan setelah restart.
pub struct Saved {
    pub prefs: MiniPrefs,
    pub tiles: Vec<TileItem>,
    pub tasks: Vec<TaskEntry>,
    pub note: String,
}

pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("MINI_OS_CONF") {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "linux") {
        PathBuf::from("/var/lib/os-ui/mini.conf")
    } else {
        std::env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("mini-os").join("mini.conf"))
            .unwrap_or_else(|| PathBuf::from("mini-os.conf"))
    }
}

pub fn encode(prefs: &MiniPrefs, tiles: &[TileItem], tasks: &[TaskEntry], note: &str) -> String {
    let u = &prefs.ui;
    let mut s = format!(
        "theme={}\naccent={}\nwallpaper={}\ntile={}\nicons={}\nstroke={}\nspeed={}\nbrightness={}\nvolume={}\nmuted={}\nclock24={}\ntz={}\ntimeout={}\ntextscale={}\n",
        u.theme.label(),
        u.accent.label(),
        u.wallpaper.label(),
        u.tile_style.label(),
        prefs.icon_mode.label(),
        prefs.stroke.label(),
        u8::from(prefs.speed == SpeedMode::SlowMo),
        prefs.brightness,
        prefs.volume,
        u8::from(prefs.muted),
        u8::from(prefs.clock_24h),
        prefs.tz_hours,
        prefs.timeout_secs,
        prefs.text_scale,
    );
    for (key, on) in [("bold", prefs.bold_text), ("spacing", prefs.wide_spacing), ("contrast", u.high_contrast)] {
        if on {
            s.push_str(&format!("{key}=1\n"));
        }
    }
    if prefs.timer_secs != 60 {
        s.push_str(&format!("timer={}\n", prefs.timer_secs));
    }
    for (k, v) in &prefs.kv {
        s.push_str(&format!("x.{k}={}\n", v.replace('\\', "\\\\").replace('\n', "\\n")));
    }
    if prefs.water > 0 {
        s.push_str(&format!("water={}\n", prefs.water));
    }
    if let Some(pin) = prefs.lock_pin {
        s.push_str(&format!("lockpin={}\n", pin.encode()));
    }
    if !note.is_empty() {
        s.push_str(&format!("note={}\n", note.replace('\\', "\\\\").replace('\n', "\\n")));
    }
    for a in prefs.alarms.iter().flatten() {
        s.push_str(&format!("alarm={}:{}|{}\n", a.hour, a.minute, u8::from(a.on)));
    }
    if let Some(on) = prefs.camera {
        s.push_str(&format!("camera={}\n", u8::from(on)));
    }
    if !prefs.setup_done {
        s.push_str("setup=0\n");
    }
    if let Some((from, to)) = prefs.quiet {
        s.push_str(&format!("quiet={from}-{to}\n"));
    }
    if let Some(hue) = u.custom_hue {
        s.push_str(&format!("hue={hue}\n"));
    }
    for (name, number) in &prefs.contacts {
        s.push_str(&format!("contact={number}|{}\n", name.replace('\n', " ")));
    }
    for t in tiles {
        let (w, h) = t.size.span();
        s.push_str(&format!("pin={}|{w}x{h}\n", t.app.title()));
    }
    for t in tasks {
        s.push_str(&format!("task={}|{}\n", u8::from(t.done), t.text.replace('\n', " ")));
    }
    s
}

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(match chars.next() {
                Some('n') => '\n',
                Some(other) => other,
                None => '\\',
            }),
            c => out.push(c),
        }
    }
    out
}

pub fn decode(raw: &str, mut base: Saved) -> Saved {
    let mut tiles = Vec::new();
    let mut tasks = Vec::new();
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let p = &mut base.prefs;
        let num = v.parse::<i32>().ok();
        if let Some(k) = k.strip_prefix("x.") {
            let mut nilai = String::new();
            let mut huruf = v.chars();
            while let Some(c) = huruf.next() {
                match c {
                    '\\' => nilai.extend(huruf.next().map(|c| if c == 'n' { '\n' } else { c })),
                    c => nilai.push(c),
                }
            }
            p.kv.insert(k.to_string(), nilai);
            continue;
        }
        match k {
            "theme" => p.ui.theme = if v == "Light" { ThemeMode::Light } else { ThemeMode::Dark },
            "accent" => {
                if let Some(a) = FluentAccent::ALL.iter().find(|a| a.label() == v) {
                    p.ui.accent = *a;
                }
            }
            "wallpaper" => {
                if let Some(a) = WallpaperStyle::ALL.iter().find(|a| a.label() == v) {
                    p.ui.wallpaper = *a;
                }
            }
            "tile" => p.ui.tile_style = if v == "Solid" { TileStyle::Solid } else { TileStyle::Mica },
            "icons" => {
                p.icon_mode = match v {
                    "Mono" => IconMode::Mono,
                    "Fill" => IconMode::Fill,
                    _ => IconMode::Duotone,
                };
            }
            "stroke" => {
                if let Some(a) = StrokeWeight::ALL.iter().find(|a| a.label() == v) {
                    p.stroke = *a;
                }
            }
            "speed" => p.speed = if v == "1" { SpeedMode::SlowMo } else { SpeedMode::Normal },
            "brightness" => p.brightness = num.unwrap_or(p.brightness).clamp(10, 100),
            "volume" => p.volume = num.unwrap_or(p.volume).clamp(0, 100),
            "muted" => p.muted = v == "1",
            "clock24" => p.clock_24h = v == "1",
            "water" => p.water = num.unwrap_or(0).clamp(0, 12) as u32,
            "timer" => p.timer_secs = num.unwrap_or(60).clamp(1, 3600) as u32,
            "tz" => p.tz_hours = num.unwrap_or(p.tz_hours).clamp(-12, 14),
            "timeout" => p.timeout_secs = num.unwrap_or(0).max(0) as u32,
            "textscale" => p.text_scale = num.unwrap_or(100).clamp(90, 130) as u16,
            "bold" => p.bold_text = v == "1",
            "spacing" => p.wide_spacing = v == "1",
            "contrast" => p.ui.high_contrast = v == "1",
            "note" => base.note = unescape(v),
            "alarm" => {
                let parsed = v.split_once('|').and_then(|(time, on)| {
                    let (h, m) = time.split_once(':')?;
                    let (hour, minute): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
                    (hour < 24 && minute < 60).then_some(Alarm { hour, minute, on: on == "1" })
                });
                if let (Some(alarm), Some(slot)) = (parsed, p.alarms.iter_mut().find(|a| a.is_none())) {
                    *slot = Some(alarm);
                }
            }
            "quiet" => {
                p.quiet = v.split_once('-').and_then(|(a, b)| {
                    let (a, b): (u8, u8) = (a.parse().ok()?, b.parse().ok()?);
                    (a <= 24 && b <= 24).then_some((a, b))
                });
            }
            "hue" => p.ui.custom_hue = num.map(|h| h.clamp(0, 359)),
            "contact" => {
                if let Some((number, name)) = v.split_once('|') {
                    p.contacts.push((name.to_string(), number.to_string()));
                }
            }
            "camera" => p.camera = Some(v == "1"),
            "setup" => p.setup_done = v == "1",
            "lockpin" => p.lock_pin = PinHash::decode(v),
            "pin" => {
                if let Some((name, size)) = v.split_once('|') {
                    // nama lama di konfigurasi yang sudah tersimpan
                    let name = match name {
                        "Health" => "Water",
                        "Media" => "Music",
                        "System & RAM" => "Memory",
                        lain => lain,
                    };
                    let app = MiniAppId::ALL_SORTED.iter().find(|a| a.title() == name);
                    let size = match size {
                        "1x1" => Some(TileSize::S1x1),
                        "2x1" => Some(TileSize::S2x1),
                        "2x2" => Some(TileSize::S2x2),
                        "4x2" => Some(TileSize::S4x2),
                        _ => None,
                    };
                    if let (Some(&app), Some(size)) = (app, size) {
                        tiles.push(TileItem { app, size });
                    }
                }
            }
            "task" => {
                if let Some((done, text)) = v.split_once('|') {
                    tasks.push(TaskEntry { text: text.to_string(), done: done == "1" });
                }
            }
            _ => {}
        }
    }
    if !tiles.is_empty() {
        base.tiles = tiles;
    }
    if !tasks.is_empty() {
        base.tasks = tasks;
    }
    base
}

pub fn store(path: &std::path::Path, body: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    // `fsync` sebelum rename: HP yang mati mendadak tidak meninggalkan berkas kosong.
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        std::io::Write::write_all(&mut f, body.as_bytes())?;
        f.sync_all()
    });
    if written.is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mini::state::default_tiles;

    #[test]
    fn formats_date_and_time() {
        // 2026-12-22 16:05:00 UTC == 23:05 WIB, hari Selasa
        let n = format_at(1_797_955_500, 7, true);
        assert_eq!((n.time.as_str(), n.date.as_str(), n.greeting), ("23:05", "Tuesday, Dec 22", "Good evening"));
        assert_eq!(format_at(1_797_955_500, 7, false).time, "11:05 PM");
    }

    #[test]
    fn prefs_round_trip() {
        let mut prefs = MiniPrefs::default();
        prefs.ui.theme = ThemeMode::Light;
        prefs.ui.accent = FluentAccent::Rust;
        prefs.tz_hours = 9;
        let tasks = vec![TaskEntry { text: "a|b=c".into(), done: true }];
        let raw = encode(&prefs, &default_tiles()[..3], &tasks, "");
        let got = decode(&raw, Saved { prefs: MiniPrefs::default(), tiles: Vec::new(), tasks: Vec::new(), note: String::new() });
        assert_eq!(got.prefs.ui.theme, ThemeMode::Light);
        assert_eq!(got.prefs.ui.accent, FluentAccent::Rust);
        assert_eq!((got.prefs.tz_hours, got.tiles.len()), (9, 3));
        assert_eq!((got.tasks[0].text.as_str(), got.tasks[0].done), ("a|b=c", true));
    }
}
