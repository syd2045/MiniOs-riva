//! Tes alur lewat sentuhan sungguhan (Down/Move/Up) pada frame yang benar-benar dirender.

use std::thread::sleep;
use std::time::Duration;

use os_hal::radio::WifiNetwork;

use crate::canvas::Backbuffer;
use crate::PointerEvent as P;

use mini_ui_kit::components::{EditOp, PinKey};

use super::pin::PinHash;
use super::state::{default_tiles, Field, MiniAction as A, MiniAppId as App, MiniPrefs, ScreenAct, SettingsPage as Page};
use super::{system, MiniOs};

/// Jalankan sampai tidak ada lagi yang bergerak, paling lama `maks` tick.
pub(super) fn tunggu_diam(os: &mut MiniOs, maks: usize) {
    let mut diam = 0;
    for _ in 0..maks {
        sleep(Duration::from_millis(5));
        diam = if os.tick() { 0 } else { diam + 1 };
        if diam >= 25 {
            break;
        }
    }
}

struct Phone {
    os: MiniOs,
    bb: Backbuffer,
}

impl Phone {
    fn new() -> Self {
        Self::sized(1280)
    }

    fn sized(height: i32) -> Self {
        let mut os = MiniOs::new(720, height, "test");
        // Jangan baca/tulis konfigurasi atau hardware milik mesin pengembang.
        os.conf_path = std::env::temp_dir().join(format!("mini-os-test-{}.conf", std::process::id()));
        os.prefs = MiniPrefs::default();
        os.tiles = default_tiles();
        os.tasks = ["satu", "dua", "tiga"].map(|t| super::state::TaskEntry { text: t.into(), done: false }).into();
        os.saved_body = system::encode(&os.prefs, &os.tiles, &os.tasks, "");
        os.debug_hardware(|hw| hw.backlight = None);
        let mut p = Self { os, bb: Backbuffer::new(720, height as u32) };
        p.settle();
        p
    }

    fn unlocked() -> Self {
        let mut p = Self::new();
        p.swipe((360, 1000), (360, 600));
        assert!(!p.os.locked, "swipe up harus membuka kunci");
        p
    }

    fn settle(&mut self) {
        tunggu_diam(&mut self.os, 180);
        self.os.render(&mut self.bb);
    }

    fn swipe(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.os.handle_event(P::Down { x: from.0, y: from.1 });
        for i in 1..=4 {
            self.os.handle_event(P::Move { x: from.0 + (to.0 - from.0) * i / 4, y: from.1 + (to.1 - from.1) * i / 4 });
        }
        self.os.handle_event(P::Up { x: to.0, y: to.1 });
        self.settle();
    }

    fn tap(&mut self, x: i32, y: i32) {
        self.os.handle_event(P::Down { x, y });
        self.os.handle_event(P::Up { x, y });
        self.settle();
    }

    fn press(&mut self, a: A) {
        // halaman utama Settings digambar layar Kadar
        let kadar = match a {
            A::Settings(page) => tombol_settings(page),
            _ => None,
        };
        let (x, y) = self.os.debug_find(a).or_else(|| kadar.and_then(|k| self.os.debug_kadar(k))).unwrap_or_else(|| panic!("tombol {a:?} tidak ada di layar"));
        self.tap(x, y);
    }

    fn open(&mut self, app: App) {
        use super::kadar::Aksi;
        self.swipe((250, 1262), (500, 1262));
        let (x, y) = self.os.debug_kadar(Aksi::Search(crate::apps::layar::SearchAksi::Cari)).expect("kolom cari");
        self.tap(x, y);
        for c in app.title().chars().take(4) {
            let key = super::keyboard::Key::Char(c.to_ascii_lowercase());
            let k = self.os.kb.layout(720, 1280).into_iter().find(|k| k.key == key).expect("tombol huruf");
            self.tap(k.x + k.w / 2, k.y + k.h / 2);
        }
        let hasil = self.os.hasil_cari(A::OpenApp(app)).expect("app di hasil cari");
        let (x, y) = self.os.debug_kadar(hasil).expect("baris hasil");
        self.tap(x, y);
        assert_eq!(self.os.active_app, Some(app));
    }

    fn task_view(&mut self) {
        self.os.handle_event(P::Down { x: 360, y: 1262 });
        sleep(Duration::from_millis(380));
        self.os.tick();
        self.os.handle_event(P::Up { x: 360, y: 1262 });
        self.settle();
        assert!(self.os.tasks_open, "tahan pill harus membuka Task View");
    }

    fn apps(&self) -> Vec<App> {
        self.os.task_list.iter().map(|t| t.app).collect()
    }
}

#[test]
fn edge_swipe_goes_back() {
    let mut p = Phone::unlocked();
    p.open(App::Settings);
    p.press(A::Settings(Page::Sound));
    p.swipe((5, 600), (220, 600));
    assert_eq!((p.os.active_app, p.os.settings_page), (Some(App::Settings), Page::Root));
    p.open(App::Clock);
    p.swipe((5, 600), (220, 600));
    assert_eq!(p.os.active_app, None);
}

#[test]
fn task_view_keeps_and_closes_apps() {
    let mut p = Phone::unlocked();
    p.open(App::Calculator);
    // Pindah lewat Search tanpa pulang dulu: kalkulator tidak boleh hilang.
    p.open(App::Clock);
    p.task_view();
    assert_eq!(p.apps(), vec![App::Clock, App::Calculator]);
    assert!(!p.os.task_list[0].thumb.is_empty() || p.os.task_list[0].live.is_some());

    p.swipe((360, 700), (360, 300));
    assert!(p.os.tasks_open && p.os.active_app.is_none(), "geser kartu menutup, bukan membuka");
    assert_eq!(p.apps(), vec![App::Calculator]);

    p.swipe((360, 700), (360, 300));
    assert!(p.apps().is_empty(), "geser kartu ke atas menutup app");
}

#[test]
fn task_view_resumes_settings_page() {
    let mut p = Phone::unlocked();
    p.open(App::Settings);
    p.press(A::Settings(Page::Sound));
    p.task_view();
    p.press(A::TaskOpen(0));
    assert_eq!((p.os.active_app, p.os.settings_page), (Some(App::Settings), Page::Sound));
}

#[test]
fn wifi_password_is_typed_on_bottom_keyboard() {
    let mut p = Phone::unlocked();
    p.os.debug_hardware(|hw| {
        hw.saved_wifi = vec!["Rumah".into()];
        hw.wifi_networks = ["Rumah", "Kantor"]
            .iter()
            .map(|s| WifiNetwork { ssid: (*s).into(), signal_dbm: -50, secured: true })
            .collect();
    });
    p.open(App::Settings);
    p.press(A::Settings(Page::Wifi));
    tekan_wifi(&mut p, 0);
    assert_eq!(p.os.settings_page, Page::Wifi, "jaringan tersimpan tidak minta sandi");
    tekan_wifi(&mut p, 1);
    assert!(p.os.formulir.as_ref().is_some_and(|f| f.judul == "Kantor"));
    use crate::apps::layar::FormulirAksi as F;
    p.os.render(&mut p.bb);
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Formulir(F::Isi(0))).expect("kolom sandi");
    p.tap(x, y);
    let k = p.os.kb.layout(720, 1280)[0];
    assert!(k.y > 640, "keyboard harus di bawah");
    p.tap(k.x + k.w / 2, k.y + k.h / 2);
    assert_eq!(p.os.formulir.as_ref().unwrap().kolom[0].isi, "q");
    p.os.dispatch(A::NavBack);
    assert!(p.os.kb_field.is_none() && p.os.formulir.is_some(), "kembali menutup keyboard dulu");
    p.os.render(&mut p.bb);
    assert!(p.os.debug_kadar(super::kadar::Aksi::Formulir(F::Simpan)).is_none(), "Connect mati sebelum 8 karakter");
    p.os.dispatch(A::NavBack);
    assert!(p.os.formulir.is_none());
}

#[test]
fn power_button_turns_screen_off_and_locks() {
    let mut p = Phone::unlocked();
    p.open(App::Media);
    p.os.power_button();
    assert!(p.os.tick(), "satu frame hitam harus digambar");
    p.os.render(&mut p.bb);
    assert!(p.bb.pixels.iter().all(|&px| px & 0x00FF_FFFF == 0));
    assert!(p.os.screen_off && p.os.locked);
    p.tap(360, 640);
    assert!(p.os.screen_off, "ketukan pertama belum membangunkan layar");
    p.tap(360, 640);
    assert!(!p.os.screen_off && p.os.locked && p.os.active_app.is_none());
    assert_eq!(p.apps(), vec![App::Media]);
}

#[test]
fn long_press_tile_enters_edit_mode_without_opening_it() {
    let mut p = Phone::unlocked();
    let (x, y) = p.os.debug_find(A::OpenApp(App::Clock)).expect("tile jam");
    p.os.handle_event(P::Down { x, y });
    sleep(Duration::from_millis(560));
    p.os.tick();
    p.os.render(&mut p.bb);
    p.os.handle_event(P::Up { x, y });
    p.settle();
    assert!(p.os.edit_mode && p.os.active_app.is_none());
    p.os.render(&mut p.bb);
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Start(crate::apps::layar::StartAksi::Selesai)).expect("Done");
    p.tap(x, y);
    assert!(!p.os.edit_mode);
}

#[test]
fn failed_saved_network_asks_for_password_again() {
    let mut p = Phone::unlocked();
    p.os.debug_hardware(|hw| {
        hw.saved_wifi = vec!["Rumah".into()];
        hw.wifi_failed = Some("Rumah".into());
        // Jaringan lama sudah tersambung lagi dan menimpa pesan status.
        hw.wifi_status_msg = "Connected: Kantor".into();
        hw.wifi_networks = vec![WifiNetwork { ssid: "Rumah".into(), signal_dbm: -50, secured: true }];
    });
    p.open(App::Settings);
    p.press(A::Settings(Page::Wifi));
    tekan_wifi(&mut p, 0);
    assert!(p.os.formulir.is_some(), "sandi diminta lagi");
}

#[test]
fn volume_keys_change_volume_and_unmute() {
    let mut p = Phone::unlocked();
    p.os.prefs.volume = 95;
    p.os.prefs.muted = true;
    p.os.volume_key(1);
    assert_eq!((p.os.prefs.volume, p.os.prefs.muted), (100, false));
    p.os.volume_key(-1);
    assert_eq!(p.os.prefs.volume, 93);
}

#[test]
fn android_apps_are_listed_and_launch_from_all_apps() {
    let mut p = Phone::unlocked();
    let i = p.os.android.apps.iter().position(|a| a.package == "com.brave.browser").expect("brave");
    p.swipe((600, 700), (150, 700));
    assert!(p.os.in_apps);
    p.press(A::AndroidLaunch(i));
    assert_eq!(p.os.active_app, Some(App::Android));
    assert_eq!(p.os.take_android_launch().as_deref(), Some("com.brave.browser"));
}

#[test]
fn shell_draws_over_android_during_gestures_and_sheets() {
    let mut p = Phone::unlocked();
    let i = p.os.android.apps.iter().position(|a| a.package == "com.brave.browser").expect("brave");
    p.swipe((600, 700), (150, 700));
    p.press(A::AndroidLaunch(i));
    p.os.clear_android_launching();
    p.os.android_fb.pixels.fill(0xFF12_3456);
    p.os.android_fb_valid = true;
    p.settle();
    assert!(p.os.android_gets_input() && !p.os.shell_overlaps_android());

    // Jari mulai tepat di bawah area sentuh Android (tidak boleh zona mati).
    p.os.handle_event(P::Down { x: 360, y: 1185 });
    p.os.handle_event(P::Move { x: 360, y: 900 });
    assert!(p.os.is_android_app_foreground() && p.os.shell_overlaps_android());
    p.os.render(&mut p.bb);
    assert!(p.os.drag_card().is_some(), "kartu harus mengikuti jari seperti app bawaan");
    p.os.handle_event(P::Up { x: 360, y: 900 });
    p.settle();
    assert_eq!(p.os.active_app, None);

    // Dibuka lagi dari Task View: snapshot terakhir (di-blur + overlay kaca PR #44) langsung tampil,
    // bukan layar hitam kosong.
    p.task_view();
    p.os.android_fb.pixels.fill(0);
    p.press(A::TaskOpen(0));
    let px = p.bb.pixels[640 * 720 + 360];
    assert!(px != 0 && px != 0xFF00_0000, "snapshot resume blur harus tergambar, dapat {px:#x}");

    // Quick Settings menutupi app tanpa mengirimnya ke latar belakang.
    p.os.clear_android_launching();
    p.settle();
    p.swipe((500, 1262), (250, 1262));
    assert!(p.os.is_android_app_foreground() && !p.os.android_gets_input() && p.os.shell_overlaps_android());
}

#[test]
fn terminal_has_quick_ping_and_typing() {
    let mut p = Phone::unlocked();
    p.open(App::Terminal);
    assert!(p.os.debug_find(A::TermRun(0)).is_some());
    p.press(A::Focus(super::state::Field::Terminal));
    let k = p.os.kb.layout(720, 1280)[0];
    p.tap(k.x + k.w / 2, k.y + k.h / 2);
    assert_eq!(p.os.term.input, "q");
    p.os.dispatch(A::NavBack); // gesture tepi: tombol dek tertutup keyboard
    assert!(p.os.kb_field.is_none() && p.os.active_app == Some(App::Terminal));
}

#[test]
fn flick_keeps_scrolling_and_glows_at_the_end() {
    let mut p = Phone::unlocked();
    p.swipe((360, 1000), (360, 200));
    let (value, max) = p.os.scroll_state();
    assert!(max > 0 && value > 0, "Start harus bisa digulir: {value}/{max}");
    // Tarik jauh melewati ujung: posisi tetap di batas.
    for _ in 0..3 {
        p.swipe((360, 1000), (360, 200));
    }
    let (value, max) = p.os.scroll_state();
    assert_eq!(value, max);
}

#[test]
fn large_text_is_wider_and_saved() {
    let mut p = Phone::unlocked();
    let small = p.os.fonts.measure_width("Settings", 28);
    p.os.dispatch(A::SetTextScale(115));
    assert!(p.os.fonts.measure_width("Settings", 28) > small);
    let body = super::system::encode(&p.os.prefs, &p.os.tiles, &p.os.tasks, "");
    assert!(body.contains("textscale=115"));
}

fn hold_power(p: &mut Phone) {
    p.os.power_key(true);
    sleep(Duration::from_millis(620));
    p.os.tick();
    p.os.power_key(false);
    p.settle();
}

#[test]
fn short_power_press_locks_and_holding_opens_power_menu() {
    let mut p = Phone::unlocked();
    p.os.power_key(true);
    p.os.power_key(false);
    assert!(p.os.screen_off, "tekan singkat mematikan layar");
    hold_power(&mut p);
    assert!(!p.os.screen_off, "tahan membangunkan layar dan membuka menu");
    use crate::apps::layar::PowerAksi as F;
    assert!(p.os.debug_kadar(super::kadar::Aksi::Power(F::Baris(0))).is_some());
    assert!(p.os.debug_find(A::OpenApp(App::Weather)).is_none(), "di belakang menu tidak bisa disentuh");
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Power(F::Batal)).expect("batal");
    p.tap(x, y);
    assert!(!p.os.daya_terbuka());
}

#[test]
fn power_press_from_off_wakes_on_press_not_release() {
    let mut p = Phone::unlocked();
    p.os.power_key(true);
    p.os.power_key(false);
    assert!(p.os.screen_off, "tekan singkat mematikan layar");
    // Satu tekan dari layar mati harus langsung menyala, tanpa menunggu dilepas.
    p.os.power_key(true);
    assert!(!p.os.screen_off, "bangun terjadi saat ditekan, bukan dilepas");
    p.os.power_key(false);
    assert!(!p.os.screen_off, "lepas setelah terbangun tidak mematikan layar lagi");
}

#[test]
fn reset_settings_asks_with_a_dialog() {
    let mut p = Phone::unlocked();
    p.os.prefs.text_scale = 115;
    p.os.dispatch(A::ResetSettings);
    p.settle();
    assert_eq!(p.os.prefs.text_scale, 115, "belum disetujui");
    p.press(A::ModalConfirm);
    assert_eq!(p.os.prefs.text_scale, 100);
    assert!(p.os.modal.is_none());
}

#[test]
fn holding_an_app_in_the_list_opens_its_menu_and_undo_restores_tile() {
    let mut p = Phone::unlocked();
    p.swipe((600, 600), (100, 600));
    assert!(p.os.in_apps);
    // App pertama di daftar yang juga punya tile di Start.
    let (pinned, (x, y)) = p
        .os
        .tiles
        .iter()
        .find_map(|t| p.os.debug_find(A::OpenApp(t.app)).map(|at| (t.app, at)))
        .expect("ada app ber-tile di daftar");
    p.os.handle_event(P::Down { x, y });
    sleep(Duration::from_millis(580));
    p.os.tick();
    p.os.handle_event(P::Up { x, y });
    p.settle();
    assert!(p.os.modal.is_some() && p.os.active_app.is_none(), "menu terbuka, app tidak");
    let before = p.os.tiles.clone();
    p.press(A::ModalItem(1));
    assert!(p.os.tiles.len() == before.len() - 1);
    p.press(A::Undo);
    assert_eq!(p.os.tiles.len(), before.len());
    assert!(p.os.tiles.iter().zip(&before).all(|(a, b)| a.app == b.app), "kembali ke posisi semula");
    assert!(p.os.tiles.iter().any(|t| t.app == pinned));
}

#[test]
fn low_battery_warns_once_per_level() {
    let mut p = Phone::unlocked();
    let set = |p: &mut Phone, pct: u8| {
        p.os.debug_hardware(|hw| {
            if let Some(b) = hw.battery.as_mut() {
                b.capacity_pct = pct;
                b.charging = false;
            }
        });
        p.os.check_battery()
    };
    p.os.debug_hardware(|hw| hw.battery = Some(os_hal::power::BatteryStatus { name: "battery".into(), capacity_pct: 40, status: String::new(), charging: false }));
    assert!(!set(&mut p, 40));
    assert!(set(&mut p, 14));
    p.os.modal = None;
    assert!(!set(&mut p, 12), "ambang 15% hanya sekali");
    assert!(set(&mut p, 5));
}

fn type_pin(p: &mut Phone, pin: &str) {
    for c in pin.chars() {
        tekan_pin(p, PinKey::Digit(c as u8 - b'0'));
    }
}

#[test]
fn pin_guards_the_lock_screen_and_slows_guessing() {
    let mut p = Phone::new();
    p.os.prefs.lock_pin = Some(PinHash::new("2580"));
    p.swipe((360, 1000), (360, 600));
    assert!(p.os.locked && p.os.pin.is_some(), "geser hanya membuka keypad");
    p.swipe((360, 1000), (360, 300));
    assert!(p.os.locked);
    for _ in 0..5 {
        type_pin(&mut p, "1111");
    }
    type_pin(&mut p, "2580");
    assert!(p.os.locked, "PIN benar pun ditolak selagi jeda");
    p.os.pin_retry_at = None;
    type_pin(&mut p, "2580");
    assert!(!p.os.locked && p.os.pin.is_none());
}

#[test]
fn pin_is_set_from_settings_and_survives_reset() {
    let mut p = Phone::unlocked();
    p.os.dispatch(A::PinSet);
    p.settle();
    type_pin(&mut p, "135790");
    type_pin(&mut p, "135890");
    assert!(p.os.prefs.lock_pin.is_none(), "tidak sama");
    type_pin(&mut p, "135790");
    type_pin(&mut p, "135790");
    assert!(p.os.prefs.lock_pin.is_some_and(|h| h.matches("135790")));

    let saved = system::encode(&p.os.prefs, &p.os.tiles, &p.os.tasks, "");
    assert!(saved.contains("lockpin=6$") && !saved.contains("135790"));

    p.os.dispatch(A::ResetSettings);
    p.settle();
    p.press(A::ModalConfirm);
    assert!(p.os.prefs.lock_pin.is_some(), "reset tidak menghapus PIN");

    p.os.dispatch(A::PinRemove);
    p.settle();
    type_pin(&mut p, "135790");
    assert!(p.os.prefs.lock_pin.is_none());
}

#[test]
fn notifications_pop_up_list_and_can_be_swiped_away() {
    let mut p = Phone::unlocked();
    p.os.notify(App::Clock, "Timer complete", "Countdown finished");
    p.os.notify(App::Settings, "Wi-Fi connected", "Rumah");
    p.settle();
    assert_eq!(p.os.notes.rects.len(), 1, "kartu melayang untuk yang terbaru");
    let a = p.os.notes.rects[0].1;
    p.swipe((360, a.1 + 60), (360, a.1 - 40));
    assert!(p.os.notes.heads_up.is_none() && p.os.notes.list.len() == 2, "geser ke atas hanya menyembunyikan");

    p.swipe((360, 8), (360, 400));
    let baris = super::kadar::Aksi::Panel(crate::apps::layar::PanelAksi::Buka(p.os.notes.list[0].id));
    let (_, y) = p.os.debug_kadar(baris).expect("tarik status bar menampilkan daftar");
    p.swipe((600, y), (200, y));
    assert_eq!(p.os.notes.list.len(), 1);
    assert!(p.os.panel_terbuka(), "panel tetap terbuka");
    p.os.dispatch(A::ClearNotes);
    assert!(p.os.notes.list.is_empty());
}

#[test]
fn tapping_a_notification_opens_its_app() {
    let mut p = Phone::unlocked();
    p.os.notify(App::Clock, "Timer complete", "Countdown finished");
    p.settle();
    let a = p.os.notes.rects[0].1;
    p.tap(360, a.1 + 60);
    assert_eq!(p.os.active_app, Some(App::Clock));
}

fn type_keys(p: &mut Phone, s: &str) {
    for c in s.chars() {
        let key = if c == ' ' { super::keyboard::Key::Space } else { super::keyboard::Key::Char(c) };
        let k = p.os.kb.layout(720, 1280).into_iter().find(|k| k.key == key).expect("tombol");
        p.tap(k.x + k.w / 2, k.y + k.h / 2);
    }
}

#[test]
fn note_supports_cursor_clipboard_suggestions_and_is_saved() {
    let mut p = Phone::unlocked();
    p.open(App::Notes);
    p.os.catatan_baru("");
    p.os.dispatch(A::Focus(Field::Note));
    p.settle();
    type_keys(&mut p, "besok ru");
    let saran = p.os.tombol_saran(&p.os.tebakan()).into_iter().find(|k| k.key == super::keyboard::Key::Saran(0)).expect("saran");
    p.tap(saran.x + saran.w / 2, saran.y + saran.h / 2);
    assert_eq!(p.os.note, "besok rumah ");

    // Ketuk di depan teks memindah kursor ke awal.
    let first = p.os.text_stops[0];
    p.tap(first.1, first.2);
    type_keys(&mut p, "x");
    assert_eq!(p.os.note, "xbesok rumah ");

    // Tahan lama memilih kata, lalu salin dan tempel di akhir.
    let at = p.os.text_stops[3];
    p.os.handle_event(P::Down { x: at.1, y: at.2 });
    sleep(Duration::from_millis(580));
    p.os.tick();
    p.os.handle_event(P::Up { x: at.1, y: at.2 });
    p.settle();
    p.press(A::Edit(EditOp::Copy));
    assert_eq!(p.os.clipboard, "xbesok");
    let end = *p.os.text_stops.last().unwrap();
    p.tap(end.1, end.2);
    // Ketuk sekali lagi di posisi kursor memunculkan bar tempel.
    p.tap(end.1, end.2);
    p.press(A::Edit(EditOp::Paste));
    assert_eq!(p.os.note, "xbesok rumah xbesok");

    let saved = system::encode(&p.os.prefs, &p.os.tiles, &p.os.tasks, "a\\n\nb");
    let back = system::decode(&saved, system::Saved { prefs: MiniPrefs::default(), tiles: Vec::new(), tasks: Vec::new(), note: String::new() });
    assert_eq!(back.note, "a\\n\nb");
}

#[test]
fn photos_viewer_zooms_on_double_tap_and_swipes_between_pictures() {
    let mut p = Phone::unlocked();
    p.open(App::Photos);
    p.os.load_pictures();
    p.os.dispatch(A::ViewPicture(0));
    p.settle();
    let double = |p: &mut Phone| {
        for _ in 0..2 {
            p.os.handle_event(P::Down { x: 360, y: 640 });
            p.os.handle_event(P::Up { x: 360, y: 640 });
        }
        p.settle();
    };
    double(&mut p);
    assert!(p.os.content.viewer.is_some_and(|v| v.1.zoom > 1.0));
    p.swipe((600, 640), (100, 640));
    assert_eq!(p.os.content.viewer.map(|v| v.0), Some(0), "selagi diperbesar, geser hanya menggeser gambar");
    double(&mut p);
    p.swipe((600, 640), (100, 640));
    assert_eq!(p.os.content.viewer.map(|v| v.0), Some(1));
    p.swipe((360, 300), (360, 800));
    assert!(p.os.content.viewer.is_none() && p.os.active_app == Some(App::Photos));
}

#[test]
fn pulling_down_refreshes() {
    let mut p = Phone::unlocked();
    p.open(App::Files);
    p.os.files.entries.clear();
    p.swipe((360, 300), (360, 620));
    assert!(!p.os.files.entries.is_empty(), "tarik ke bawah memuat ulang");
}

#[test]
fn alarm_is_set_and_saved() {
    let mut p = Phone::unlocked();
    p.open(App::Clock);
    // layar pertama Clock = Timer Kadar; tabnya tombol ikon
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Timer(crate::apps::layar::TimerAksi::Tab(2))).expect("tab alarm");
    p.tap(x, y);
    use crate::apps::layar::{AlarmformAksi as F, AlarmsAksi as L};
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Alarms(L::Tambah)).expect("tambah");
    p.tap(x, y);
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Alarmform(F::Simpan)).expect("simpan");
    p.tap(x, y);
    let alarm = p.os.prefs.alarms[0].expect("tersimpan");
    p.os.check_alarms();
    assert!(!p.os.alarm_berbunyi(), "tidak berbunyi begitu disimpan");
    let saved = system::encode(&p.os.prefs, &p.os.tiles, &p.os.tasks, "");
    let back = system::decode(&saved, system::Saved { prefs: MiniPrefs::default(), tiles: Vec::new(), tasks: Vec::new(), note: String::new() });
    assert_eq!(back.prefs.alarms[0], Some(alarm));

}

#[test]
fn camera_asks_permission_and_note_can_be_shared() {
    let mut p = Phone::unlocked();
    p.open(App::Camera);
    p.press(A::Screen(ScreenAct::DenyCamera));
    assert_eq!(p.os.prefs.camera, Some(false));
    let izin = super::kadar::Aksi::Camera(crate::apps::layar::CameraAksi::Izinkan);
    let (x, y) = p.os.debug_kadar(izin).expect("tombol izin");
    p.tap(x, y);
    p.press(A::Screen(ScreenAct::AllowCamera));
    assert_eq!(p.os.prefs.camera, Some(true));

    p.os.dispatch(A::GoHome);
    p.settle();
    p.open(App::Notes);
    p.os.catatan_baru("beli susu");
    p.settle();
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Notes(crate::apps::layar::NotesAksi::Bagi)).expect("tombol bagikan");
    p.tap(x, y);
    p.press(A::ModalItem(1));
    assert_eq!(p.os.tasks.last().map(|t| t.text.as_str()), Some("beli susu"));
}

#[test]
fn quiet_hours_custom_colour_range_and_places() {
    let mut p = Phone::unlocked();
    p.os.prefs.quiet = Some((0, 24));
    p.os.notify(App::Clock, "Timer complete", "x");
    assert!(p.os.notes.heads_up.is_none() && p.os.notes.list.len() == 1, "jam tenang: masuk daftar tanpa kartu");

    p.os.prefs.ui.custom_hue = Some(300);
    let saved = system::encode(&p.os.prefs, &p.os.tiles, &p.os.tasks, "");
    assert!(saved.contains("quiet=0-24") && saved.contains("hue=300"));

    p.open(App::Files);
    use crate::apps::layar::FilesAksi as F;
    p.os.dispatch(A::GoFolder(0));
    p.settle();
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Files(F::Tempat)).expect("Places");
    p.tap(x, y);
    p.press(A::ModalItem(3));
    assert_eq!(p.os.files.current_dir, std::env::temp_dir());
    assert!(p.os.modal.is_none());
}

#[test]
fn reading_mode_widens_text_and_raises_contrast() {
    use mini_ui_kit::{ThemeMode, UiConfig, UiTokens};
    let mut fonts = crate::canvas::FontEngine::new();
    let plain = fonts.measure_width("Pengaturan layar", 28);
    fonts.wide = true;
    let wide = fonts.measure_width("Pengaturan layar", 28);
    fonts.set_bold(true);
    assert!(wide > plain && fonts.measure_width("Pengaturan layar", 28) > wide);
    // Rasio kontras WCAG: teks paling redup pun minimal 7:1 terhadap latar.
    let lum = |c: u32| {
        let ch = |s: u32| {
            let v = ((c >> s) & 255) as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    };
    for theme in [ThemeMode::Dark, ThemeMode::Light] {
        let t = UiTokens::from_config(UiConfig { theme, high_contrast: true, ..UiConfig::default() });
        let (a, b) = (lum(t.fg_ter), lum(t.base_bg));
        assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 7.0, "{theme:?}");
    }
}

/// Alat, bukan tes: tulis daftar gambar GPU dan hasil CPU layar Home.
/// `MINI_OS_DUMP=<folder> cargo test -p os-ui --lib dump_home -- --ignored`
#[test]
#[ignore]
fn dump_home() {
    let dir = std::path::PathBuf::from(std::env::var("MINI_OS_DUMP").expect("MINI_OS_DUMP"));
    for (name, apps) in [("home", false), ("apps", true)] {
        let mut p = Phone::unlocked();
        if apps {
            p.swipe((600, 600), (100, 600));
        }
        p.os.render(&mut p.bb);
        let cpu: Vec<u8> = p.bb.pixels.iter().flat_map(|px| px.to_le_bytes()).collect();
        std::fs::write(dir.join(format!("{name}.cpu")), cpu).unwrap();
        p.bb.list = Some(Default::default());
        p.os.render(&mut p.bb);
        std::fs::write(dir.join(format!("{name}.dl")), p.bb.list.take().unwrap().frame()).unwrap();
    }
}

/// Alat, bukan tes: rekam animasi sungguhan sebagai deretan frame GPU (`[panjang u32][frame]`).
#[test]
#[ignore]
fn dump_anim() {
    let dir = std::path::PathBuf::from(std::env::var("MINI_OS_DUMP").expect("MINI_OS_DUMP"));
    let mut p = Phone::unlocked();
    let mut out = Vec::new();
    let mut record = |p: &mut Phone| {
        for _ in 0..50 {
            sleep(Duration::from_millis(16));
            p.os.tick();
            p.bb.list = Some(Default::default());
            p.os.render(&mut p.bb);
            let frame = p.bb.list.take().unwrap().frame();
            out.extend_from_slice(&(frame.len() as u32).to_le_bytes());
            out.extend_from_slice(&frame);
        }
    };
    let gesture = |p: &mut Phone, from: (i32, i32), to: (i32, i32)| {
        p.os.handle_event(P::Down { x: from.0, y: from.1 });
        for i in 1..=4 {
            p.os.handle_event(P::Move { x: from.0 + (to.0 - from.0) * i / 4, y: from.1 + (to.1 - from.1) * i / 4 });
        }
        p.os.handle_event(P::Up { x: to.0, y: to.1 });
    };
    record(&mut p);
    gesture(&mut p, (600, 600), (100, 600)); // ke All apps
    record(&mut p);
    gesture(&mut p, (100, 600), (600, 600)); // kembali
    record(&mut p);
    gesture(&mut p, (100, 640), (100, 640)); // buka tile cuaca
    record(&mut p);
    gesture(&mut p, (360, 1262), (360, 900)); // pulang
    record(&mut p);
    std::fs::write(dir.join("anim.seq"), out).unwrap();
}

/// Home dan All apps digambar lewat daftar GPU harus sama dengan jalur CPU, di dua
/// ukuran layar (16:9 dan 20:9).
#[test]
fn gpu_list_draws_the_same_screen() {
    let mut player = super::replay_tests::Player::default();
    for height in [1280, 1600] {
        for apps in [false, true] {
            let mut p = Phone::sized(height);
            p.swipe((360, height - 280), (360, height - 680));
            assert!(!p.os.locked);
            if apps {
                p.swipe((600, 600), (100, 600));
            }
            p.os.render(&mut p.bb);
            let cpu = p.bb.pixels.clone();
            p.bb.list = Some(Default::default());
            p.os.render(&mut p.bb);
            let frame = p.bb.list.take().unwrap().frame();
            let (mean, far) = player.difference((720, height), &frame, &cpu);
            println!("tinggi {height} apps={apps}: rata-rata {mean:.2}, jauh {far:.2}%");
            assert!(mean < 3.0 && far < 2.0, "tinggi {height} apps={apps}: rata-rata {mean:.2}, jauh {far:.2}%");
        }
    }
}

#[test]
fn app_kosong_tersembunyi_dan_kontak_tersimpan() {
    for hidden in [App::Messages, App::Mail, App::Windows, App::Benchmark] {
        assert!(!App::ALL_SORTED.contains(&hidden));
        assert!(!default_tiles().iter().any(|t| t.app == hidden));
    }
    let mut prefs = MiniPrefs::default();
    prefs.contacts.push(("Budi|S".into(), "0812".into()));
    let body = super::system::encode(&prefs, &default_tiles(), &[], "");
    let base = super::system::Saved { prefs: MiniPrefs::default(), tiles: Vec::new(), tasks: Vec::new(), note: String::new() };
    assert_eq!(super::system::decode(&body, base).prefs.contacts, prefs.contacts);
}

/// Ketuk tombol keypad PIN di layar.
fn tekan_pin(p: &mut Phone, tombol: PinKey) {
    use crate::apps::layar::PinAksi as F;
    let aksi = match tombol {
        PinKey::Digit(d) => F::Angka(u32::from(d)),
        PinKey::Delete => F::Hapus,
        PinKey::Cancel => F::Batal,
        PinKey::Next => return,
    };
    p.os.render(&mut p.bb);
    if let Some((x, y)) = p.os.debug_kadar(super::kadar::Aksi::Pin(aksi)) {
        p.tap(x, y);
    }
}

/// Tombol di halaman utama Settings yang menuju halaman itu.
fn tombol_settings(page: super::state::SettingsPage) -> Option<super::kadar::Aksi> {
    use crate::apps::layar::SettingsAksi as S;
    use super::state::SettingsPage as P;
    let a = match page {
        P::Wifi => S::Wifi,
        P::Sound => S::Bunyi,
        P::Display => S::Tampilan,
        P::Security => S::Kunci,
        P::Gestures => S::Gerak,
        P::DateTime => S::Tanggal,
        P::Bluetooth => S::Bt,
        P::Android => S::Android,
        P::About => S::Tentang,
        P::Battery => S::Baterai,
        P::Notifications => S::Kabar,
        P::Find => S::Cari,
        P::Limits => S::Waktu,
        P::Saver => S::Lega,
        P::Clip => S::Papan,
        P::Root | P::Backup | P::Update | P::Hardware | P::Gyro => return None,
    };
    Some(super::kadar::Aksi::Settings(a))
}

/// Ketuk baris jaringan Wi-Fi di layar Settings Wi-Fi.
fn tekan_wifi(p: &mut Phone, i: usize) {
    use crate::apps::layar::HalamanAksi as W;
    p.os.render(&mut p.bb);
    let (x, y) = p.os.debug_kadar(super::kadar::Aksi::Halaman(W::Ketuk(i as u32 + 1))).expect("baris wifi");
    p.tap(x, y);
}

/// Seret pelan tanpa melepas jari.
fn seret(p: &mut Phone, dari: (i32, i32), ke: (i32, i32)) {
    p.os.handle_event(P::Down { x: dari.0, y: dari.1 });
    for i in 1..=8 {
        sleep(Duration::from_millis(12));
        p.os.handle_event(P::Move { x: dari.0 + (ke.0 - dari.0) * i / 8, y: dari.1 + (ke.1 - dari.1) * i / 8 });
        p.os.tick();
        p.os.render(&mut p.bb);
    }
    // berhenti sebentar: lajunya nol, jadi jaraknya yang menentukan
    sleep(Duration::from_millis(100));
}

#[test]
fn app_berputar_mengikuti_jari_dan_bisa_batal() {
    let mut p = Phone::unlocked();
    p.open(App::Clock);
    let awal = p.bb.pixels.clone();
    // Swipe tepi kiri sedikit: kembali, tampilannya persis seperti semula
    seret(&mut p, (6, 640), (86, 640));
    assert!(p.os.turn.as_ref().is_some_and(|t| t.dipegang()) && p.os.active_app == Some(App::Clock));
    assert!(p.bb.pixels != awal, "layar ikut jari");
    p.os.handle_event(P::Up { x: 86, y: 640 });
    p.settle();
    assert!(p.os.active_app == Some(App::Clock) && p.os.turn.is_none());
    // Swipe tepi kiri setengah jalan: diteruskan ke Start, bukan Task View
    seret(&mut p, (6, 640), (360, 640));
    sleep(Duration::from_millis(300));
    p.os.tick();
    p.os.handle_event(P::Up { x: 360, y: 640 });
    p.settle();
    assert!(p.os.active_app.is_none() && !p.os.tasks_open && !p.os.in_apps);

    // tepi layar: halaman dalam mundur satu, halaman utama berputar ke Start
    p.open(App::Settings);
    p.press(A::Settings(Page::Sound));
    seret(&mut p, (6, 640), (300, 640));
    assert!(p.os.turn.is_none());
    p.os.handle_event(P::Up { x: 300, y: 640 });
    p.settle();
    assert_eq!((p.os.active_app, p.os.settings_page), (Some(App::Settings), Page::Root));
    seret(&mut p, (6, 640), (300, 640));
    assert!(p.os.turn.is_some());
    p.os.handle_event(P::Up { x: 300, y: 640 });
    p.settle();
    assert!(p.os.active_app.is_none());
}

/// Frame pertama saat menutup harus sama dengan layar yang ditutup, bukan gambar ulang gaya lama.
#[test]
fn app_ditutup_tetap_dengan_wajahnya() {
    let mut p = Phone::unlocked();
    for app in [App::Clock, App::Notes, App::Calculator] {
        p.open(app);
        let layar = p.bb.pixels.clone();
        p.os.dispatch(A::GoHome);
        p.os.render(&mut p.bb);
        let beda = layar.iter().zip(&p.bb.pixels).filter(|(a, b)| a != b).count();
        assert!(beda * 50 < layar.len(), "{}: {beda} piksel berubah", app.title());
        p.settle();
    }
}

/// `KADAR_GERAK=<folder>`: simpan frame buka dan tutup pada waktu tertentu, untuk disandingkan dengan mockup.
#[test]
fn potret_gerak() {
    let Ok(dir) = std::env::var("KADAR_GERAK") else { return };
    let mut p = Phone::unlocked();
    p.os.debug_contoh();
    p.settle();
    p.os.render(&mut p.bb);
    let simpan = |p: &mut Phone, nama: &str, t: f32| {
        if let Some(turn) = p.os.turn.as_mut() {
            turn.t = t;
        }
        p.os.render(&mut p.bb);
        let mut isi = b"P6 720 1280 255\n".to_vec();
        isi.extend(p.bb.pixels.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
        std::fs::write(format!("{dir}/{nama}-{t}.ppm"), isi).unwrap();
    };
    let (x, y) = p.os.debug_find(A::OpenApp(App::Calculator)).expect("tile");
    p.os.handle_event(P::Down { x, y });
    p.os.handle_event(P::Up { x, y });
    for t in [40.0, 120.0, 200.0, 250.0, 300.0, 400.0] {
        simpan(&mut p, "buka", t);
    }
    p.settle();
    p.os.dispatch(A::GoHome);
    for t in [20.0, 60.0, 100.0, 160.0, 260.0, 400.0] {
        simpan(&mut p, "tutup", t);
    }
}

/// Android di depan dan diam: shell tidak boleh meminta frame, dari layar mana pun ia datang.
#[test]
fn shell_is_idle_behind_a_still_android_app() {
    let mut p = Phone::unlocked();
    let i = p.os.android.apps.iter().position(|a| a.package == "com.brave.browser").expect("brave");
    p.swipe((600, 700), (150, 700));
    p.press(A::AndroidLaunch(i));
    p.settle();
    p.os.render(&mut p.bb);
    assert!(p.os.kadar_bergerak(), "layar Membuka harus tetap beranimasi selama tampil");
    p.os.clear_android_launching();
    p.os.android_fb.pixels.fill(0xFF12_3456);
    p.os.android_fb_valid = true;
    let mut berhias = 0;
    for (nama, _) in super::kadar::daftar() {
        // susunan terakhir milik layar ini, lalu app Android kembali di depan
        p.os.gambar_lepas(nama, &mut p.bb);
        berhias += usize::from(p.os.kadar_animasi);
        p.os.render(&mut p.bb);
        assert!(p.os.is_android_app_foreground());
        assert!(!p.os.kadar_bergerak(), "sisa animasi layar {nama} masih meminta frame");
    }
    assert!(berhias > 0, "tidak ada layar beranimasi yang ikut diuji");
    p.os.tick();
    let ulang = (0..60).filter(|_| { sleep(Duration::from_millis(5)); p.os.tick() }).count();
    // tick() juga menggambar tepat di pergantian menit
    assert!(ulang <= 1, "{ulang} dari 60 putaran menggambar ulang");
}
