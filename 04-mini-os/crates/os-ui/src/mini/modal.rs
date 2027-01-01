//! Lapisan modal shell: dialog konfirmasi, menu daya, menu konteks, dan snackbar "Undo".

use std::time::{Duration, Instant};

use mini_ui_kit::MiniIcon;

use crate::canvas::Backbuffer;

use super::state::{MiniAction, MiniAppId, TaskEntry, TileItem, TileSize};
use super::MiniOs;

const LONG_PRESS: Duration = Duration::from_millis(520);
const POWER_HOLD: Duration = Duration::from_millis(600);

const MODAL_NAIK: Duration = Duration::from_millis(300);

/// Satu baris pilihan di lembar atau menu.
pub(super) struct Pilihan {
    pub ikon: MiniIcon,
    pub nama: String,
    /// Keterangan di kanan, mis. "Now".
    pub nilai: &'static str,
    pub aksi: MiniAction,
}

pub(super) fn pilihan(ikon: MiniIcon, nama: impl Into<String>, aksi: MiniAction) -> Pilihan {
    Pilihan { ikon, nama: nama.into(), nilai: "", aksi }
}

pub(super) type Items = Vec<Pilihan>;

pub(super) enum ModalKind {
    /// `action = None` berarti alert satu tombol.
    Dialog { title: String, message: String, confirm: &'static str, danger: bool, action: Option<MiniAction> },
    /// `tahan` = tombol hapus di bawah pilihan, harus ditahan.
    Sheet { title: String, pesan: String, items: Items, tahan: Option<(&'static str, MiniAction)> },
    Permission { title: String, message: String },
    /// Tujuan bagikan, digambar sebagai petak.
    Share { title: String, items: Items },
    Drawer { title: &'static str, items: Items },
    /// Menu app di All apps; `baris` = urutannya di daftar.
    App { baris: usize, items: Items },
}

pub(super) struct Modal {
    pub kind: ModalKind,
    pub mulai: Instant,
}

impl Modal {
    /// Kemajuan animasi naik 0..1 (`MO.sheet` di mockup).
    pub fn maju(&self) -> f32 {
        mini_view::kurva(self.mulai.elapsed().as_secs_f32() / MODAL_NAIK.as_secs_f32())
    }
}

pub(super) enum Undo {
    Task(usize, TaskEntry),
    /// Cara mengembalikannya.
    Balik(Box<dyn FnOnce(&mut MiniOs) + Send>),
}

pub(super) struct Snack {
    pub message: String,
    pub until: Instant,
    pub undo: Undo,
}

impl Snack {
    pub fn new(message: String, undo: Undo) -> Self {
        Self { message, until: Instant::now() + super::TOAST, undo }
    }
}

impl MiniOs {
    /// Lembar pilihan dari bawah (`ask` di mockup).
    pub(super) fn tanya(&mut self, title: impl Into<String>, pesan: impl Into<String>, items: Items) {
        self.open_modal(ModalKind::Sheet { title: title.into(), pesan: pesan.into(), items, tahan: None });
    }

    /// Seperti `tanya`, dengan tombol hapus yang harus ditahan (`hold` di mockup).
    #[allow(dead_code)]
    pub(super) fn tanya_tahan(&mut self, title: impl Into<String>, pesan: impl Into<String>, items: Items, nama: &'static str, aksi: MiniAction) {
        self.open_modal(ModalKind::Sheet { title: title.into(), pesan: pesan.into(), items, tahan: Some((nama, aksi)) });
    }

    /// Bagian 0..1 tombol hapus yang sedang ditahan.
    pub(super) fn maju_tahan(&self) -> f32 {
        let kena = self.press.is_some_and(|(x, y)| self.hits.iter().rev().find(|h| h.contains(x, y)).is_some_and(|h| h.action == MiniAction::TahanHapus));
        if kena { (self.pressed_at.elapsed().as_secs_f32() / 0.8).min(1.0) } else { 0.0 }
    }

    fn cek_tahan(&mut self) -> bool {
        let Some(Modal { kind: ModalKind::Sheet { tahan: Some((_, aksi)), .. }, .. }) = &self.modal else { return false };
        let (aksi, maju) = (*aksi, self.maju_tahan());
        if maju >= 1.0 {
            self.modal = None;
            self.press = None;
            self.owner = super::Owner::None;
            self.dispatch(aksi);
        }
        maju > 0.0
    }

    pub(super) fn modal_bergerak(&self) -> bool {
        self.modal.as_ref().is_some_and(|m| m.mulai.elapsed() < MODAL_NAIK + Duration::from_millis(40))
    }

    pub(super) fn open_modal(&mut self, kind: ModalKind) {
        self.close_keyboard();
        self.modal = Some(Modal { kind, mulai: Instant::now() });
        self.dirty = true;
    }

    /// Dialog konfirmasi untuk aksi berbahaya; `true` bila pengguna sudah menyetujuinya.
    pub(super) fn confirmed(&mut self, action: MiniAction) -> bool {
        if self.approved.take() == Some(action) {
            return true;
        }
        let (title, message, confirm) = match action {
            MiniAction::Reboot => ("Restart phone?", "Apps that are open will be closed.".to_string(), "Restart"),
            MiniAction::Poweroff => ("Power off?", "The phone stays off until you press the power button.".to_string(), "Power off"),
            MiniAction::ResetSettings => ("Reset settings?", "Theme, tiles and preferences go back to their defaults.".to_string(), "Reset"),
            MiniAction::WifiForget => {
                let ssid = self.hw.wifi_connected_ssid.clone().unwrap_or_default();
                ("Forget network?", format!("The phone will no longer connect to {ssid} automatically."), "Forget")
            }
            _ => ("Continue?", String::new(), "OK"),
        };
        self.open_modal(ModalKind::Dialog { title: title.into(), message, confirm, danger: true, action: Some(action) });
        false
    }

    pub(super) fn modal_confirm(&mut self) {
        if let Some(Modal { kind: ModalKind::Dialog { action: Some(action), .. }, .. }) = self.modal.take() {
            self.approved = Some(action);
            self.dispatch(action);
        }
    }

    pub(super) fn modal_item(&mut self, idx: usize) {
        let Some(modal) = self.modal.take() else { return };
        if let ModalKind::Share { items, .. } = &modal.kind {
            if let Some(tujuan) = items.get(idx).map(|p| &p.nama) {
                let n = self.bobot_bagikan(tujuan) as u32;
                self.prefs.kv.insert(format!("share.{tujuan}"), n.to_string());
            }
        }
        let (ModalKind::Sheet { items, .. } | ModalKind::Share { items, .. } | ModalKind::App { items, .. } | ModalKind::Drawer { items, .. }) = modal.kind else {
            return;
        };
        if let Some(p) = items.get(idx) {
            self.dispatch(p.aksi);
        }
    }

    pub(super) fn open_power_menu(&mut self) {
        self.close_keyboard();
        self.modal = None;
        self.stats.refresh(std::time::Instant::now());
        self.simpanan::<super::kadar::power::Daya>().buka = true;
        self.dirty = true;
    }

    /// Tombol Power mentah dari runner: tekan saat layar mati langsung bangun (tanpa tunggu lepas),
    /// tekan singkat saat menyala mematikan layar, tahan membuka menu daya.
    pub fn power_key(&mut self, pressed: bool) {
        if pressed {
            // Tekan dari layar mati: bangun seketika saat ditekan (selayaknya OS),
            // bukan menunggu dilepas. `power_woke` menandai asal tekan ini agar
            // lepasnya tidak dianggap tekan-singkat pemutus layar.
            self.power_woke = self.screen_off;
            if self.screen_off {
                self.wake();
            }
            self.power_down = Some(Instant::now());
        } else {
            let was = self.power_down.take();
            let woke = std::mem::take(&mut self.power_woke);
            if was.is_some() && !woke && !self.screen_off {
                // Lepas setelah tekan singkat saat layar menyala => matikan layar.
                self.power_button();
            }
        }
    }

    /// Dipanggil tiap tick: tombol daya ditahan, atau jari diam lama di daftar app.
    pub(super) fn check_holds(&mut self) -> bool {
        if self.power_down.is_some_and(|at| at.elapsed() >= POWER_HOLD) {
            // Lepas tombol sesudah ini tidak boleh dihitung sebagai tekan singkat.
            self.power_down = None;
            self.power_woke = false;
            if self.screen_off {
                self.wake();
            }
            self.open_power_menu();
            return true;
        }
        if self.cek_tahan() {
            return true;
        }
        if self.row_hold() {
            return true;
        }
        if self.text_long_press() {
            return true;
        }
        self.check_long_press()
    }

    fn check_long_press(&mut self) -> bool {
        let listing = self.in_apps && self.active_app.is_none() && !self.locked && !self.tasks_open;
        if !listing || self.modal.is_some() || self.jump_open || self.gestures.moved {
            return false;
        }
        let Some((x, y)) = self.press.filter(|_| self.pressed_at.elapsed() >= LONG_PRESS) else { return false };
        let Some(action) = self.hits.iter().rev().find(|h| h.contains(x, y)).map(|h| h.action) else { return false };
        let Some(n) = self.baris_app().iter().position(|b| b.aksi == action) else { return false };
        // Tahan lama sudah dipakai; melepas jari tidak boleh membuka app.
        self.press = None;
        self.owner = super::Owner::None;
        self.menu_app(n);
        true
    }

    pub(super) fn pin_app(&mut self, app: MiniAppId) {
        if !self.tiles.iter().any(|t| t.app == app) {
            self.tiles.push(TileItem { app, size: TileSize::S1x1 });
            self.show_toast(format!("{} pinned to Start", app.title()));
        }
    }

    /// Pesan dengan tombol Undo yang menjalankan `balik`.
    pub(super) fn urungkan(&mut self, pesan: impl Into<String>, balik: impl FnOnce(&mut MiniOs) + Send + 'static) {
        self.toast = None;
        self.snack = Some(Snack::new(pesan.into(), Undo::Balik(Box::new(balik))));
    }

    pub(super) fn undo(&mut self) {
        match self.snack.take().map(|s| s.undo) {
            Some(Undo::Task(idx, task)) => self.tasks.insert(idx.min(self.tasks.len()), task),
            Some(Undo::Balik(f)) => f(self),
            None => {}
        }
        self.toast = None;
    }

    /// Peringatan baterai lemah, sekali per ambang (15% dan 5%).
    pub(super) fn check_battery(&mut self) -> bool {
        let Some((pct, charging)) = self.hw.battery.as_ref().map(|b| (b.capacity_pct, b.charging)) else { return false };
        if charging || pct > 15 {
            self.battery_warned = 100;
            return false;
        }
        let level = if pct <= 5 { 5 } else { 15 };
        if level >= self.battery_warned || self.modal.is_some() {
            return false;
        }
        self.battery_warned = level;
        self.notify(MiniAppId::Settings, "Battery low", &format!("{pct}% remaining"));
        self.open_modal(ModalKind::Dialog {
            title: "Battery low".into(),
            message: format!("{pct}% remaining. Plug in the charger soon."),
            confirm: "OK",
            danger: false,
            action: None,
        });
        true
    }

    pub(super) fn render_modal(&mut self, bb: &mut Backbuffer) {
        let Some(modal) = self.modal.take() else { return };
        let p = modal.maju();
        // Selagi modal terbuka, hanya modal yang bisa disentuh.
        self.notes.rects.clear();
        self.hits.clear();
        self.sliders.clear();
        if !self.render_lembar(bb, &modal.kind, p) {
            self.render_menu(bb, &modal.kind, p);
        }
        self.modal = Some(modal);
    }
}
