//! Cadangan saat GPU mati: gambar ke `bb`, salin ke framebuffer, lalu flip.

use std::time::Instant;

use os_ui::canvas::Backbuffer;
use os_ui::mini::MiniOs;

use super::Turn;
use crate::android::{Session, View};
use crate::fb_device::FbDevice;
use crate::wl_compositor::EmbeddedCompositor;

pub struct CpuPath {
    fb: FbDevice,
    /// Halaman framebuffer yang masih harus disalin penuh.
    stale_pages: u8,
    prev_rows: Option<(usize, usize)>,
    fps: Fps,
}

impl CpuPath {
    pub fn new(fb: FbDevice) -> Self {
        Self { fb, stale_pages: 2, prev_rows: None, fps: Fps::default() }
    }

    /// Panel di-unblank saat layar bangun dari mati (melengkapi backlight).
    pub fn unblank(&mut self) {
        self.fb.unblank();
    }

    /// Framebuffer basi (GPU yang menampilkan, atau isi layar berganti): salin penuh lagi.
    pub fn invalidate(&mut self) {
        self.stale_pages = 2;
        self.prev_rows = None;
    }

    pub(super) fn present(
        &mut self,
        turn: &Turn,
        os: &mut MiniOs,
        bb: &mut Backbuffer,
        compositor: Option<&mut EmbeddedCompositor>,
        session: &mut Session,
    ) {
        // Selama app di depan tanpa apa pun di atasnya, cukup salin baris yang dikirim Android:
        // potret Task Manager tidak disalin dan `os.render()` penuh tidak dipanggil.
        let app_only = turn.view != View::Shell && !turn.repaint && !turn.covered && os.android_fb_valid;
        if turn.dirty && !app_only {
            self.full(turn, os, bb, compositor, session);
        } else if let Some(rows) = turn.app.dirty_rows {
            self.rows(rows, bb);
            // Release SEBELUM flip untuk menghilangkan stall DequeueBuffer saat Brave menggulir.
            if let Some(comp) = compositor {
                if turn.app.committed || !turn.dirty {
                    comp.finish_frame();
                }
            }
            self.fb.flip_buffer();
        } else if turn.app.committed {
            if let Some(comp) = compositor {
                comp.finish_frame();
            }
        }
    }

    fn rows(&mut self, (y0, y1): (usize, usize), bb: &Backbuffer) {
        let (stride, bpp) = (self.fb.stride, self.fb.bpp);
        let double = self.fb.has_double_buffer();
        if self.stale_pages > 0 {
            bb.present_to_fb(self.fb.backbuffer_mut(), stride, bpp);
            self.stale_pages -= 1;
        } else {
            // Dengan dua halaman, halaman ini juga belum punya baris dari frame sebelumnya.
            let (from, to) = match self.prev_rows {
                Some((p0, p1)) if double => (y0.min(p0), y1.max(p1)),
                _ => (y0, y1),
            };
            bb.present_rows_to_fb(self.fb.backbuffer_mut(), stride, bpp, from, to);
        }
        self.prev_rows = Some((y0, y1));
    }

    /// Gambar ulang seluruh layar (Home, shade, transisi, baru masuk atau keluar app).
    fn full(
        &mut self,
        turn: &Turn,
        os: &mut MiniOs,
        bb: &mut Backbuffer,
        compositor: Option<&mut EmbeddedCompositor>,
        session: &mut Session,
    ) {
        session.keep_snapshot(os, bb);
        let t_r = Instant::now();
        os.render(bb);
        session.shell_over_app |= turn.covered;
        let render_us = t_r.elapsed().as_micros() as u64;
        let t_b = Instant::now();
        let (stride, bpp, fb_w, fb_h, swap_rb) = (
            self.fb.stride,
            self.fb.bpp,
            self.fb.width as usize,
            self.fb.height as usize,
            self.fb.swap_rb(),
        );
        if bpp == 32 && (bb.width as usize != fb_w || bb.height as usize != fb_h || swap_rb) {
            blit_scaled(bb, self.fb.backbuffer_mut(), fb_w, fb_h, stride, swap_rb);
        } else {
            bb.present_to_fb(self.fb.backbuffer_mut(), stride, bpp);
        }
        self.stale_pages = if self.fb.has_double_buffer() { 1 } else { 0 };
        self.prev_rows = None;
        let blit_us = t_b.elapsed().as_micros() as u64;
        if turn.app.committed {
            if let Some(comp) = compositor {
                comp.finish_frame();
            }
        }
        let t_p = Instant::now();
        self.fb.flip_buffer();
        self.fps.add(render_us, blit_us, t_p.elapsed().as_micros() as u64);
    }
}

/// Salin `Backbuffer` (`u32` `0xAARRGGBB`) ke framebuffer dengan scaling penuh & swap R↔B otomatis bila diperlukan.
fn blit_scaled(
    bb: &Backbuffer,
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    dst_stride: usize,
    swap_rb: bool,
) {
    let src_w = bb.width as usize;
    let src_h = bb.height as usize;
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return;
    }
    let src = &bb.pixels;
    for y in 0..dst_h {
        let sy = (y * src_h) / dst_h;
        let srow = sy * src_w;
        let drow = y * dst_stride;
        if drow + dst_w * 4 > dst.len() {
            break;
        }
        for x in 0..dst_w {
            let sx = (x * src_w) / dst_w;
            let si = srow + sx;
            if si >= src.len() {
                break;
            }
            let px = src[si];
            let r = ((px >> 16) & 0xFF) as u8;
            let g = ((px >> 8) & 0xFF) as u8;
            let b = (px & 0xFF) as u8;
            let di = drow + x * 4;
            if swap_rb {
                dst[di] = r;
                dst[di + 1] = g;
                dst[di + 2] = b;
                dst[di + 3] = 0xFF;
            } else {
                dst[di] = b;
                dst[di + 1] = g;
                dst[di + 2] = r;
                dst[di + 3] = 0xFF;
            }
        }
    }
}

/// Rata-rata waktu 30 frame CPU, ditulis ke /run/os-fps.log.
#[derive(Default)]
struct Fps {
    frames: u32,
    render_us: u64,
    blit_us: u64,
    pan_us: u64,
    max_us: u64,
}

impl Fps {
    fn add(&mut self, render_us: u64, blit_us: u64, pan_us: u64) {
        self.frames += 1;
        self.render_us += render_us;
        self.blit_us += blit_us;
        self.pan_us += pan_us;
        self.max_us = self.max_us.max(render_us + blit_us + pan_us);
        if self.frames < 30 {
            return;
        }
        let ms = |us: u64| us as f64 / (self.frames as f64 * 1000.0);
        let (r_ms, b_ms, p_ms) = (ms(self.render_us), ms(self.blit_us), ms(self.pan_us));
        let max_ms = self.max_us as f64 / 1000.0;
        let tot = r_ms + b_ms + p_ms;
        let fps = if tot > 0.01 { 1000.0 / tot } else { 0.0 };
        let line = format!(
            "os-ui avg(30f): render={r_ms:.2}ms blit={b_ms:.2}ms pan={p_ms:.2}ms total={tot:.2}ms max={max_ms:.2}ms (~{fps:.1} FPS)\n"
        );
        let _ = std::fs::write("/run/os-fps.log", &line);
        *self = Self::default();
    }
}
