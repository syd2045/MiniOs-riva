//! MINI OS — Fluent 2 Tiles Shell & Reusable Component Library Integration.

mod files;
mod modal;
mod notify;
mod content;
mod screens;
mod textinput;
pub mod pin;
mod stats;
mod actions;
pub mod all_apps;
pub mod anim;
mod apps;
pub mod chrome;
pub mod gestures;
mod input;
pub mod keyboard;
pub mod overlays;
pub mod painter_adapter;
mod scene;
mod settings;
mod isi_ubin;
pub mod state;
mod turnstile;
pub mod system;
mod tasks;
mod terminal;
pub mod ui;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidImeEvent {
    Char(char),
    Backspace,
    Enter,
}

use mini_ui_kit::components::HitRect;
use mini_ui_kit::{MiniIconCache, Scroller, Spring};
use os_hal::service::{HardwareService, HardwareSnapshot, HwCommand};

use crate::android::AndroidState;
use crate::canvas::{Backbuffer, FontEngine};
use crate::SystemAction;

use anim::Rect;
use turnstile::Turn;
use gestures::{GestureCommand, GestureController};
use keyboard::{Key, Keyboard};
use state::{default_tiles, Field, MiniAction, MiniAppId, MiniPrefs, SettingsPage, TaskEntry, TileItem};

/// Tinggi status bar & batas bawah area app — harus sama dengan asumsi `fb_runner`/`wslg_runner`.
pub const STATUS_H: i32 = 48;
/// Satu frame panel 60 Hz, dalam detik.
use self::files::FilesState;
use self::modal::{Modal, Snack};
use self::notify::Notes;
use self::content::Content;
use self::screens::System;
use mini_ui_kit::components::{Area, Caret, Stops};
use self::pin::PinPad;
use self::stats::LiveStats;
const FRAME: f32 = 1.0 / 60.0;
/// Lama pesan singkat tampil (`MO.toastShow` di mockup).
const TOAST: Duration = Duration::from_secs(5);
pub const NAV_H: i32 = 84;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    #[allow(dead_code)] // dipakai lagi setelah audio jalan (tahap C)
    Media,
    QuietFrom,
    QuietTo,
}

/// Siapa pemilik sentuhan yang sedang berlangsung.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Owner {
    Viewer { x: i32, y: i32, last: (i32, i32) },
    RowSwipe { x: i32 },
    RowDrag,
    Text { x: i32, y: i32, long: bool },
    Note { id: u32, x: i32, y: i32 },
    None,
    Gesture,
    Keyboard,
    Slider(SliderKind, i32, i32),
    TaskView { x: i32, y: i32, scroll: f32 },
    /// Sentuhan di layar Kadar (tombol atau bidang yang ditarik).
    Kadar,
    /// Tombol yang melayang di atas semua layar.
    Atas(MiniAction),
    /// Batang volume yang melayang.
    Suara { y: i32, awal: i32 },
}

/// Entri Task View.
struct Task {
    app: MiniAppId,
    pkg: Option<String>,
    title: String,
    thumb: Vec<u32>,
    /// Jalur GPU: perintah gambar layar app, diperkecil GPU tanpa digambar CPU.
    live: Option<mini_gfx::DrawList>,
    /// Frame penuh terakhir (khusus app Android).
    snapshot: Vec<u32>,
    /// Posisi terakhir di dalam app, dipulihkan saat dibuka lagi dari Task View.
    page: SettingsPage,
    pivot: usize,
    scroll: i32,
}

/// Animasi zoom kartu app (buka, tutup, atau menuju Task View).
struct Transition {
    app: MiniAppId,
    from: Rect,
    to: Rect,
    alpha: (f32, f32),
    under_tasks: bool,
    p: Spring,
    ready: bool,
}

/// Animasi geser antar halaman di dalam app.
struct Slide {
    forward: bool,
    p: Spring,
    ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerUse {
    None,
    Transition,
    Drag,
    Pager,
    Slide,
}

pub struct MiniOs {
    pub width: i32,
    pub height: i32,
    pub prefs: MiniPrefs,
    fonts: FontEngine,
    icons: MiniIconCache,
    gestures: GestureController,
    turn: Option<Turn>,
    hide_tiles: bool,
    last_frame: Instant,
    started: Instant,
    dirty: bool,
    sys_action: SystemAction,

    // Penyimpanan
    conf_path: PathBuf,
    saved_body: String,
    last_save_check: Instant,

    // Hardware
    hw_svc: HardwareService,
    hw: HardwareSnapshot,
    hw_live: bool,
    last_second: u64,
    stats: LiveStats,
    storage_info: Vec<(String, String, i32)>,

    // Android
    android: AndroidState,
    pub android_fb: Backbuffer,
    pub android_fb_valid: bool,
    pub dockdroid_ready: bool,
    /// Jalur penggambar UI yang sedang dipakai, diisi oleh `os-init`.
    pub renderer: String,
    /// Buffer app sedang dipasang panel di bawah UI, jadi pikselnya tidak digambar.
    pub app_plane: bool,
    /// Letak bidang app bila tidak penuh: potongan sumber dan tujuan di layar (x, y, w, h).
    pub app_rect: Option<[[i32; 4]; 2]>,
    files: FilesState,
    /// Frame yang ditampilkan selagi app Android dibuka ulang.
    resume_frame: Option<Vec<u32>>,
    apps_stale: bool,
    apps_refreshed: Instant,

    // Navigasi
    locked: bool,
    lock: Spring,
    screen_off: bool,
    last_input: Instant,
    in_apps: bool,
    pager: Spring,
    active_app: Option<MiniAppId>,
    settings_page: SettingsPage,
    app_pivot: usize,
    edit_mode: bool,
    jump_open: bool,
    reach: bool,
    thumb_map: bool,

    // Task View
    tasks_open: bool,
    task_list: Vec<Task>,
    task_scroll: Spring,
    task_lift: Option<(usize, f32)>,

    // Keyboard
    kb_field: Option<Field>,
    kb: Keyboard,
    /// Kapan papan mulai naik.
    kb_sejak: Option<Instant>,
    /// Posisi kursor saat spasi mulai ditarik, dan apakah sudah bergeser.
    kb_spasi: Option<(usize, bool)>,
    kb_pressed: Option<Key>,
    kb_repeat: Option<Instant>,
    android_ime_buf: String,
    android_ime_keys: Vec<AndroidImeEvent>,
    cmd_query: String,
    formulir: Option<kadar::formulir::Formulir>,
    term: terminal::Terminal,
    term_seen: usize,
    modal: Option<Modal>,
    pin: Option<PinPad>,
    notes: Notes,
    note: String,
    content: Content,
    system: System,
    new_task: String,
    caret: Caret,
    clipboard: String,
    /// Area dan titik sentuh input yang sedang difokuskan (diisi tiap render).
    text_area: Option<(Field, Area)>,
    text_stops: Stops,
    edit_bar: bool,
    /// Salah berturut-turut; tidak disimpan, hilang saat restart.
    pin_fails: u32,
    pin_retry_at: Option<Instant>,
    /// Aksi berbahaya yang baru saja disetujui lewat dialog.
    approved: Option<MiniAction>,
    snack: Option<Snack>,
    power_down: Option<Instant>,
    /// Tekan power yang sedang berlangsung berasal dari layar mati (sudah bangun
    /// saat ditekan); lepasnya tidak boleh mematikan layar lagi.
    power_woke: bool,
    pressed_at: Instant,
    battery_warned: u8,

    // Animasi
    transition: Option<Transition>,
    slide: Option<Slide>,
    layer_a: Backbuffer,
    layer_b: Backbuffer,
    layer_c: Backbuffer,
    /// Layar dasar sebagai lapisan tetap di jalur GPU.
    screen_layer: Backbuffer,
    layer_use: LayerUse,
    pending_thumb: bool,
    /// Frame terakhir dicatat sebagai daftar GPU.
    gpu_frame: bool,
    /// Tick sebelumnya sedang menganimasikan sesuatu.
    animating: bool,
    switches: HashMap<&'static str, Spring>,

    // Scroll
    start_scroll: i32,
    start_max_scroll: i32,
    apps_scroll: i32,
    apps_max_scroll: i32,
    app_scroll: i32,
    app_max_scroll: i32,
    scroller: Scroller,
    last_move: Instant,

    // Quick settings & UI sementara
    wifi: bool,
    bt: bool,
    airplane: bool,
    flashlight: bool,
    focus: bool,
    toast: Option<(String, Instant)>,
    vol_flyout_until: Option<Instant>,

    // Data aplikasi
    tiles: Vec<TileItem>,
    tasks: Vec<TaskEntry>,
    track_idx: usize,
    media_playing: bool,
    media_prog: f32,
    city_idx: usize,
    weather_f: bool,
    steps: i32,
    water: crate::apps::water::Water,
    phone_num: String,
    calc: crate::apps::calc::Calc,
    stopwatch: crate::apps::stopwatch::Stopwatch,
    alarm_form: Option<crate::apps::alarm::Form>,
    /// (slot, menit saat jari turun, sudah digeser)
    alarm_geser: Option<(usize, u32, bool)>,
    timer: crate::apps::timer::Timer,
    /// Layar Kadar yang tampil, untuk sentuhan.
    kadar: Option<mini_view::Susunan<kadar::Aksi>>,
    kadar_huruf: mini_view::Huruf,
    kadar_tekan: Option<kadar::Aksi>,
    /// Frame terakhir memuat susunan beranimasi. Diisi `pasang`, dikosongkan tiap `render`,
    /// jadi layar yang sudah tidak tampil tidak bisa terus meminta frame.
    kadar_animasi: bool,
    /// Layar Kadar terakhir digambar; gulir kembali ke atas saat berganti.
    kadar_layar: &'static str,
    /// Layar penuh yang terbuka, paling atas di belakang.
    kadar_tumpuk: Vec<&'static str>,
    /// Nama dan gulir layar saat tumpukan mulai menutupinya.
    kadar_bawah: (&'static str, f32),
    /// Teks satu kolom yang sedang diketik (`Field::Ketik`).
    ketik: textinput::Ketik,
    /// Titik ketukan terakhir di layar Kadar.
    ketuk_di: Option<(i32, i32)>,
    /// Kotak sentuh yang melayang di atas semua layar.
    atas: Vec<HitRect<MiniAction>>,
    kadar_gulir: f32,
    kadar_gulir_awal: Option<i32>,
    kadar_simpanan: std::collections::HashMap<std::any::TypeId, Box<dyn std::any::Any + Send>>,

    // Sentuhan & hitbox frame ini
    owner: Owner,
    press: Option<(i32, i32)>,
    tap_rect: Option<Rect>,
    /// Kotak kartu terakhir saat swipe-up dilepas (awal animasi tutup).
    card_from: Option<Rect>,
    /// Layar yang akan ditutup sudah ada di `layer_c`.
    dipotret: bool,
    hits: Vec<HitRect<MiniAction>>,
    sliders: Vec<(SliderKind, i32, i32, i32)>,
    tile_rects: Vec<(usize, i32, i32, i32, i32)>,
    /// Posisi tile Start terakhir, tujuan animasi tutup app.
    tile_home: Vec<(usize, i32, i32, i32, i32)>,
    scroll_at_down: i32,
}

impl MiniOs {
    pub fn new(width: i32, height: i32, _target_label: &str) -> Self {
        let conf_path = system::config_path();
        let mut saved = system::Saved {
            prefs: MiniPrefs::default(),
            tiles: default_tiles(),
            tasks: Vec::new(),
            note: String::new(),
        };
        // Belum ada konfigurasi = pemakaian pertama di perangkat.
        let baru = !conf_path.exists();
        saved.prefs.setup_done = conf_path.exists() || !cfg!(target_os = "linux");
        if let Ok(raw) = std::fs::read_to_string(&conf_path) {
            saved = system::decode(&raw, saved);
        }
        let system::Saved { prefs, tiles, tasks, note } = saved;
        let setup_done = prefs.setup_done;
        let saved_body = system::encode(&prefs, &tiles, &tasks, &note);

        let hw_svc = HardwareService::start();
        let hw = hw_svc.snapshot();
        if hw.backlight.is_some() {
            hw_svc.send(HwCommand::SetBrightness(prefs.brightness as u8));
        }
        // `wlan0` bisa baru muncul setelah boot; disinkronkan lagi di `on_second`.
        let wifi = hw.wifi_enabled.unwrap_or(true);
        hw_svc.send(HwCommand::SetVolume(prefs.volume as u8));
        hw_svc.send(HwCommand::SetMute(prefs.muted));
        let now = Instant::now();
        let mut stats = LiveStats::default();
        stats.refresh(now);

        let timer = crate::apps::timer::Timer::baru(prefs.timer_secs);
        let mut os = Self {
            timer,
            width,
            height,
            icons: MiniIconCache::new(prefs.icon_mode, prefs.stroke),
            fonts: {
                let mut fonts = FontEngine::new();
                fonts.text_scale = prefs.text_scale;
                fonts.set_bold(prefs.bold_text);
                fonts.wide = prefs.wide_spacing;
                fonts
            },
            prefs,
            gestures: GestureController::default(),
            turn: None,
            hide_tiles: false,
            last_frame: now,
            started: now,
            dirty: true,
            sys_action: SystemAction::None,
            conf_path,
            saved_body,
            last_save_check: now,
            hw_svc,
            hw,
            hw_live: true,
            last_second: 0,
            stats,
            storage_info: Vec::new(),
            android: AndroidState::new(),
            android_fb: Backbuffer::new(width as u32, (height - STATUS_H - NAV_H).max(200) as u32),
            android_fb_valid: false,
            dockdroid_ready: false,
            renderer: "CPU".into(),
            app_plane: false,
            app_rect: None,
            files: FilesState::default(),
            resume_frame: None,
            apps_stale: false,
            apps_refreshed: now,
            locked: true,
            lock: Spring::gentle(0.0),
            screen_off: false,
            last_input: now,
            in_apps: false,
            pager: Spring::snappy(0.0),
            active_app: None,
            settings_page: SettingsPage::Root,
            app_pivot: 0,
            edit_mode: false,
            jump_open: false,
            reach: false,
            thumb_map: false,
            tasks_open: false,
            task_list: Vec::new(),
            task_scroll: Spring::snappy(0.0),
            task_lift: None,
            kb_field: None,
            kb: Keyboard::default(),
            kb_sejak: None,
            kb_spasi: None,
            kb_pressed: None,
            kb_repeat: None,
            android_ime_buf: String::new(),
            android_ime_keys: Vec::new(),
            cmd_query: String::new(),
            formulir: None,
            term: Default::default(),
            term_seen: 0,
            modal: None,
            pin: None,
            notes: Notes::default(),
            note,
            content: Content::default(),
            system: System::default(),
            new_task: String::new(),
            caret: Caret::default(),
            clipboard: String::new(),
            text_area: None,
            text_stops: Vec::new(),
            edit_bar: false,
            pin_fails: 0,
            pin_retry_at: None,
            approved: None,
            snack: None,
            power_down: None,
            power_woke: false,
            pressed_at: now,
            battery_warned: 100,
            transition: None,
            slide: None,
            layer_a: Backbuffer::new(width as u32, height as u32),
            layer_b: Backbuffer::new(width as u32, height as u32),
            layer_c: Backbuffer::new(width as u32, height as u32),
            screen_layer: Backbuffer::new(width as u32, height as u32),
            layer_use: LayerUse::None,
            pending_thumb: false,
            gpu_frame: false,
            animating: false,
            switches: HashMap::new(),
            start_scroll: 0,
            start_max_scroll: 0,
            apps_scroll: 0,
            apps_max_scroll: 0,
            app_scroll: 0,
            app_max_scroll: 0,
            scroller: Scroller::default(),
            last_move: now,
            wifi,
            bt: true,
            airplane: false,
            flashlight: false,
            focus: false,
            toast: None,
            vol_flyout_until: None,
            tiles,
            tasks,
            track_idx: 0,
            media_playing: false,
            media_prog: 28.0,
            city_idx: 0,
            weather_f: false,
            steps: 0,
            water: Default::default(),
            phone_num: String::new(),
            calc: Default::default(),
            stopwatch: Default::default(),
            alarm_form: None,
            alarm_geser: None,
            kadar: None,
            kadar_tekan: None,
            kadar_animasi: false,
            kadar_layar: "",
            kadar_tumpuk: Vec::new(),
            kadar_bawah: ("", 0.0),
            ketik: Default::default(),
            ketuk_di: None,
            atas: Vec::new(),
            kadar_gulir: 0.0,
            kadar_gulir_awal: None,
            kadar_simpanan: Default::default(),
            kadar_huruf: mini_view::Huruf::baru(include_bytes!("../../assets/Inter.ttf")),
            owner: Owner::None,
            press: None,
            tap_rect: None,
            card_from: None,
            dipotret: false,
            hits: Vec::new(),
            sliders: Vec::new(),
            tile_rects: Vec::new(),
            tile_home: Vec::new(),
            scroll_at_down: 0,
        };
        if !os.note.is_empty() {
            // simpanan lama hanya punya satu catatan
            let lama = std::mem::take(&mut os.note);
            if os.catatan().is_empty() {
                crate::apps::notes::simpan(&mut os.prefs.kv, &[lama]);
            }
        }
        if !setup_done {
            os.mulai_setup();
        }
        if cfg!(all(target_os = "linux", not(test))) {
            os.mulai_boot();
            os.sync_fsr();
        }
        if baru {
            os.susunan_bawaan();
        }
        os
    }

    // ---- API runner ----------------------------------------------------------------

    pub fn take_system_action(&mut self) -> SystemAction {
        std::mem::replace(&mut self.sys_action, SystemAction::None)
    }

    pub fn take_android_launch(&mut self) -> Option<String> {
        self.android.pending_launch.take()
    }

    pub fn take_android_ram_cap(&mut self) -> Option<u32> {
        self.android.pending_ram_cap.take()
    }

    pub fn take_android_stop(&mut self) -> bool {
        std::mem::take(&mut self.android.pending_stop)
    }

    pub fn take_android_stop_pkgs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.android.pending_stop_pkgs)
    }

    pub fn take_android_render_scale(&mut self) -> Option<u32> {
        self.android.pending_render_scale.take()
    }

    pub fn active_android_pkg(&self) -> Option<&str> {
        self.android.active_pkg.as_deref()
    }

    /// Daftar APK dibaca saat layar sudah diam (lihat `tick`), agar animasi tidak tersendat.
    pub fn refresh_android_apps(&mut self) {
        self.apps_stale = true;
    }

    pub fn clear_android_launching(&mut self) {
        self.android.launching_name = None;
        self.android.launch_elapsed = 0.0;
        if self.resume_frame.is_some() {
            self.android.unblur_fade = 1.0;
        }
        self.dirty = true;
    }

    pub fn android_viewport(&self) -> (u32, u32) {
        (self.width as u32, (self.height - NAV_H - STATUS_H).max(200) as u32)
    }

    /// App Android sedang di depan (sheet shell boleh menutupinya; app tetap hidup di belakang).
    pub fn is_android_app_foreground(&self) -> bool {
        !self.locked
            && !self.screen_off
            && !self.tasks_open
            && self.transition.is_none()
            && self.turn.is_none()
            && self.active_app == Some(MiniAppId::Android)
            && self.android.active_pkg.is_some()
            && self.android.launching_name.is_none()
    }

    /// `true` bila sentuhan di area app harus diteruskan ke Android.
    /// App Android sedang mengecil menuju Start: permukaannya masih dipakai di layar,
    /// jadi Android belum boleh disuruh pulang.
    pub fn android_shrinking(&self) -> bool {
        !self.locked
            && !self.screen_off
            && self.android.active_pkg.is_some()
            && self.transition.as_ref().is_some_and(|t| t.app == MiniAppId::Android && !t.under_tasks && t.alpha.1 == 0.0)
    }

    pub fn android_gets_input(&self) -> bool {
        self.is_android_app_foreground() && self.kb_field.is_none() && self.modal.is_none() && self.pin.is_none() && self.kadar_tumpuk.is_empty()
    }

    /// `true` bila shell harus menggambar di atas app Android (gesture, sheet, toast, volume).
    /// Selama itu runner menaruh frame Android di `android_fb`, bukan langsung ke layar.
    pub fn shell_overlaps_android(&self) -> bool {
        let gesture = self.owner == Owner::Gesture && (self.gestures.moved || self.gestures.hud.is_some());
        self.is_android_app_foreground()
            && (gesture
                || self.modal.is_some()
                || self.pin.is_some()
                || self.content.viewer.is_some()
                || !self.kadar_tumpuk.is_empty()
                || self.notes.heads_up.is_some()
                || self.toast.is_some()
                || self.vol_flyout_until.is_some())
    }

    /// `true` selama shell memegang sentuhan; runner tidak boleh meneruskan `Move` ke Android.
    pub fn gesture_active(&self) -> bool {
        self.owner != Owner::None
    }

    /// Tombol volume fisik: `step` +1 naik, -1 turun.
    pub fn volume_key(&mut self, step: i32) {
        self.prefs.volume = (self.prefs.volume + step * 7).clamp(0, 100);
        self.send_hw(HwCommand::SetVolume(self.prefs.volume as u8));
        if step > 0 && self.prefs.muted {
            self.prefs.muted = false;
            self.send_hw(HwCommand::SetMute(false));
        }
        self.tampilkan_volume();
        self.dirty = true;
    }

    pub fn is_screen_off(&self) -> bool {
        self.screen_off
    }

    /// Kecerahan layar tersimpan (0–100%), dipakai runner memulihkan backlight
    /// langsung saat layar bangun (jalur cadangan selain HwService).
    pub fn brightness_pct(&self) -> u8 {
        self.prefs.brightness as u8
    }

    /// Tombol Power fisik: matikan layar + kunci, atau nyalakan lagi.
    pub fn power_button(&mut self) {
        if self.screen_off {
            self.wake();
        } else {
            self.lock_now();
            self.set_screen_off(true);
        }
        self.dirty = true;
    }

    // ---- Alat uji render (dipakai tes & harness screenshot) -------------------------

    /// Ganti data hardware dengan data uji; snapshot asli tidak lagi dibaca.
    #[doc(hidden)]
    pub fn debug_hardware(&mut self, edit: impl FnOnce(&mut HardwareSnapshot)) {
        self.hw_live = false;
        edit(&mut self.hw);
        self.dirty = true;
    }

    /// Ganti daftar APK dengan data uji.
    #[doc(hidden)]
    pub fn debug_notify(&mut self, app: MiniAppId, title: &str, body: &str) {
        self.notify(app, title, body);
    }

    /// Tampilkan atau sembunyikan keyboard Mini OS untuk input teks aplikasi Android.
    pub fn set_android_ime(&mut self, show: bool) {
        if show {
            if self.kb_field != Some(Field::AndroidIme) {
                self.android_ime_buf.clear();
                self.open_keyboard(Field::AndroidIme);
                self.dirty = true;
            }
        } else if self.kb_field == Some(Field::AndroidIme) {
            self.close_keyboard();
            self.dirty = true;
        }
    }

    /// Ambil event tombol yang diketik untuk diteruskan ke `wl_keyboard` Android.
    pub fn take_android_ime_events(&mut self) -> Vec<AndroidImeEvent> {
        std::mem::take(&mut self.android_ime_keys)
    }

    #[doc(hidden)]
    pub fn debug_android_apps(&mut self, apps: Vec<crate::android::AndroidApp>) {
        self.android.apps = apps;
        self.apps_stale = false;
        self.apps_refreshed = Instant::now() + Duration::from_secs(3600);
        self.dirty = true;
    }

    /// Titik tengah tombol pada frame terakhir yang dirender.
    #[doc(hidden)]
    pub fn debug_find(&self, action: MiniAction) -> Option<(i32, i32)> {
        self.hits.iter().chain(&self.atas).rev().find(|h| h.action == action).map(|h| (h.x + h.w / 2, h.y + h.h / 2))
    }

    // ---- Waktu & animasi -----------------------------------------------------------

    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.0, 0.05);
        self.last_frame = now;
        // Sesudah layar diam, `dt` berisi lama menunggu (sampai 40 ms+), bukan lama satu frame.
        // Dipakai untuk animasi, itu membuang awal gerakan yang justru paling cepat.
        let step = if std::mem::replace(&mut self.animating, false) { dt } else { dt.min(FRAME) };
        let speed = self.prefs.speed;
        let mut anim = false;
        let tile_count = self.tiles.len();
        if let Some(turn) = self.turn.as_mut() {
            // Frame pertama selalu tepat satu frame, berapa pun jeda sejak ketukan.
            let ms = if turn.t > 0.0 { step * 1000.0 / speed.multiplier() } else { FRAME * 1000.0 };
            // selama dipegang jari, frame baru hanya digambar bila jarinya bergerak
            anim |= !turn.dipegang();
            if !turn.maju(ms, tile_count) {
                self.turn = None;
            }
        }

        anim |= self.pager.step(step, speed);
        anim |= self.task_scroll.step(step, speed);
        anim |= self.modal_bergerak();
        anim |= self.check_holds();
        anim |= self.step_refresh();
        anim |= self.step_heads_up();
        if self.snack.as_ref().is_some_and(|s| now >= s.until) {
            self.snack = None;
        }
        // isinya surut terus selama tampil
        anim |= self.snack.is_some() || self.toast.is_some();
        anim |= self.kb_field.is_some() && self.kb_sejak.is_some_and(|t| t.elapsed().as_millis() < 320);
        for s in self.switches.values_mut() {
            anim |= s.step(step, speed);
        }
        if self.locked && self.owner != Owner::Gesture {
            anim |= self.lock.step(step, speed);
            if self.lock.target < 0.0 && self.lock.value <= self.lock.target + 6.0 {
                self.locked = false;
                self.lock.set_immediate(0.0);
                anim = true;
            }
        }
        if let Some(tr) = self.transition.as_mut() {
            let running = tr.p.step(step, speed) && tr.p.value < 0.995;
            if !running {
                self.transition = None;
                self.layer_use = LayerUse::None;
            }
            anim = true;
        }
        if let Some(sl) = self.slide.as_mut() {
            let running = sl.p.step(step, speed) && sl.p.value < 0.995;
            if !running {
                self.slide = None;
                self.layer_use = LayerUse::None;
            }
            anim = true;
        }
        // Momentum scroll setelah jari dilepas, dan peredupan cahaya tepi
        let (mut value, max) = self.scroll_state();
        let held = self.owner != Owner::None;
        if self.scroller.step(&mut value, max, dt, held) {
            self.set_scroll(value);
            anim = true;
        }

        let hold = self.gestures.tick_hold();
        if hold != GestureCommand::None {
            // Tahan lama sudah dipakai; melepas jari tidak boleh dihitung sebagai ketukan.
            self.owner = Owner::None;
            self.press = None;
            self.apply_gesture(hold);
            anim = true;
        }
        if self.gestures.hud.is_some() {
            anim = true;
        }
        if let (Some(at), Owner::Keyboard) = (self.kb_repeat, self.owner) {
            if now >= at {
                self.press_key(Key::Backspace);
                self.kb_repeat = Some(now + Duration::from_millis(70));
                anim = true;
            }
        }
        if self.toast.as_ref().is_some_and(|t| now >= t.1) {
            self.toast = None;
            anim = true;
        }
        if self.vol_flyout_until.is_some_and(|u| now >= u) {
            self.vol_flyout_until = None;
        }
        anim |= self.vol_flyout_until.is_some();
        if self.android.launching_name.is_some() {
            self.android.launch_elapsed += dt;
            anim = true;
        }
        if self.android.unblur_fade > 0.0 {
            self.android.unblur_fade = (self.android.unblur_fade - dt / 0.38).max(0.0);
            if self.android.unblur_fade == 0.0 {
                self.resume_frame = None;
            }
            anim = true;
        }
        if self.stopwatch.berjalan() && self.layar_kadar().is_some() {
            anim = true;
        }
        anim |= self.kadar_bergerak();
        anim |= self.kadar_tahan();
        anim |= self.start_bergerak();
        if self.timer.habis() {
            self.notify(MiniAppId::Clock, "Timer complete", "Countdown finished");
            // seperti mockup: langsung ke layar "Time is up" bila ponsel sedang dipakai
            if !self.locked && !self.screen_off {
                self.dispatch(state::MiniAction::OpenApp(MiniAppId::Clock));
                self.app_pivot = 0;
            }
            anim = true;
        }
        if self.media_playing {
            let before = self.media_prog as i32;
            self.media_prog = (self.media_prog + dt * 1.6) % 100.0;
            anim |= before != self.media_prog as i32;
        }

        if self.term.revision() != self.term_seen {
            self.term_seen = self.term.revision();
            anim |= self.active_app == Some(MiniAppId::Terminal);
        }

        let second = system::epoch_secs();
        if second != self.last_second {
            self.last_second = second;
            anim |= self.on_second();
        }

        if self.prefs.timeout_secs > 0 && !self.screen_off {
            // Sentuhan di app Android tidak lewat shell, jadi jangan hitung sebagai idle.
            if self.is_android_app_foreground() {
                self.last_input = now;
            } else if now.duration_since(self.last_input) >= Duration::from_secs(u64::from(self.prefs.timeout_secs)) {
                self.lock_now();
                self.set_screen_off(true);
                anim = true;
            }
        }
        // Baca ulang daftar APK hanya saat tidak ada yang bergerak.
        let idle = self.owner == Owner::None
            && self.transition.is_none()
            && self.turn.is_none()
            && (self.pager.value - self.pager.target).abs() < 0.01;
        if self.apps_stale && idle && now.duration_since(self.apps_refreshed) >= Duration::from_millis(1500) {
            self.apps_stale = false;
            self.apps_refreshed = now;
            self.android.refresh_apps();
            anim = true;
        }
        // Menulis ke eMMC bisa menahan frame, jadi hanya saat diam.
        if now.duration_since(self.last_save_check) >= Duration::from_secs(1) && idle {
            self.last_save_check = now;
            self.save_if_changed();
        }

        self.animating = anim;
        anim |= self.android.poll_apps();
        let changed = std::mem::take(&mut self.dirty);
        // Layar mati: cukup satu frame hitam, animasi tidak perlu digambar.
        changed || (anim && !self.screen_off)
    }

    /// Pekerjaan per detik: ambil snapshot hardware & perbarui jam. `true` bila perlu gambar ulang.
    fn on_second(&mut self) -> bool {
        if cfg!(all(target_os = "linux", not(test)))
            && !std::path::Path::new("/run/gpuroot/mnt/fsr_mode").exists()
        {
            self.sync_fsr();
        }
        let mut changed = self.timer.berjalan() || self.timer.selesai.is_some();
        if self.hw_live {
            let snap = self.hw_svc.snapshot();
            if snap.revision != self.hw.revision {
                let visible = snap.wifi_connected_ssid != self.hw.wifi_connected_ssid
                    || snap.wifi_status_msg != self.hw.wifi_status_msg
                    || snap.wifi_networks != self.hw.wifi_networks
                    || snap.battery != self.hw.battery
                    || snap.wifi_enabled != self.hw.wifi_enabled
                    || snap.wifi_failed != self.hw.wifi_failed;
                if snap.wifi_enabled != self.hw.wifi_enabled {
                    if let Some(on) = snap.wifi_enabled {
                        self.wifi = on;
                    }
                }
                if snap.wifi_failed != self.hw.wifi_failed {
                    if let Some(ssid) = snap.wifi_failed.clone() {
                        self.notify(MiniAppId::Settings, "Couldn't connect", &ssid);
                    }
                }
                if snap.wifi_connected_ssid != self.hw.wifi_connected_ssid {
                    if let Some(ssid) = snap.wifi_connected_ssid.clone() {
                        self.notify(MiniAppId::Settings, "Wi-Fi connected", &ssid);
                    }
                }
                self.hw = snap;
                changed |= visible;
            }
        }
        self.catat_pakai();
        self.catat_salinan();
        changed |= self.check_battery();
        changed |= self.check_alarms();
        if system::epoch_secs() % 60 == 0 || self.content.battery_history.is_empty() {
            self.sample_battery();
        }
        // Hitung mundur jeda PIN harus terlihat berjalan.
        changed |= self.pin.is_some() && self.pin_retry_at.is_some();
        if system::epoch_secs() % 60 == 0 {
            changed = true;
        }
        if (self.settings_page == SettingsPage::About && self.active_app == Some(MiniAppId::Settings))
            || self.active_app == Some(MiniAppId::SystemInfo)
        {
            self.stats.refresh(self.started);
            changed = true;
        }
        changed
    }

    fn save_if_changed(&mut self) {
        let body = system::encode(&self.prefs, &self.tiles, &self.tasks, "");
        if body != self.saved_body {
            system::store(&self.conf_path, &body);
            self.saved_body = body;
        }
    }

    fn send_hw(&self, cmd: HwCommand) {
        if self.hw_live {
            self.hw_svc.send(cmd);
        }
    }


    fn set_screen_off(&mut self, off: bool) {
        self.screen_off = off;
        self.dirty = true;
        if self.hw.backlight.is_some() {
            let pct = if off { 0 } else { self.prefs.brightness as u8 };
            self.send_hw(HwCommand::SetBrightness(pct));
        }
    }

    fn wake(&mut self) {
        self.last_input = Instant::now();
        self.set_screen_off(false);
        self.dirty = true;
    }

    fn show_toast(&mut self, teks: impl Into<String>) {
        self.snack = None;
        self.toast = Some((teks.into(), Instant::now() + TOAST));
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod kadar_tests;
mod kadar;
mod lembar;
