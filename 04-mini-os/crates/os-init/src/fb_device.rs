//! Akses langsung `/dev/fb0` (Linux framebuffer ioctl + mmap + pan) untuk QEMU & perangkat fisik.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::raw::{c_int, c_ulong, c_void};
use std::os::unix::io::AsRawFd;
use std::ptr;

const FBIOGET_VSCREENINFO: c_ulong = 0x4600;
const FBIOPUT_VSCREENINFO: c_ulong = 0x4601;
const FBIOGET_FSCREENINFO: c_ulong = 0x4602;
const FBIOPAN_DISPLAY: c_ulong = 0x4606;
const FBIOBLANK: c_ulong = 0x4611;
const FB_ACTIVATE_FORCE: u32 = 128;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const MAP_SHARED: c_int = 1;

extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: isize,
    ) -> *mut c_void;
}

#[repr(C)]
#[derive(Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Default)]
struct FbVarScreenInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
struct FbFixScreenInfo {
    id: [u8; 16],
    smem_start: usize,
    smem_len: u32,
    fb_type: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: usize,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

impl Default for FbFixScreenInfo {
    fn default() -> Self {
        Self {
            id: [0; 16],
            smem_start: 0,
            smem_len: 0,
            fb_type: 0,
            type_aux: 0,
            visual: 0,
            xpanstep: 0,
            ypanstep: 0,
            ywrapstep: 0,
            line_length: 0,
            mmio_start: 0,
            mmio_len: 0,
            accel: 0,
            capabilities: 0,
            reserved: [0; 2],
        }
    }
}

pub struct FbDevice {
    file: File,
    vinfo: FbVarScreenInfo,
    pub width: u32,
    pub height: u32,
    pub bpp: u32,
    pub stride: usize,
    ptr: *mut u8,
    len: usize,
}

unsafe impl Send for FbDevice {}

impl FbDevice {
    pub fn open() -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/fb0")
            .or_else(|_| OpenOptions::new().read(true).write(true).open("/dev/graphics/fb0"))
            .map_err(|e| format!("Gagal buka /dev/fb0: {}", e))?;

        let mut vinfo = FbVarScreenInfo::default();
        let mut finfo = FbFixScreenInfo::default();
        if unsafe { ioctl(file.as_raw_fd(), FBIOGET_VSCREENINFO, &mut vinfo) } != 0 {
            return Err(format!("FBIOGET_VSCREENINFO gagal: {}", io::Error::last_os_error()));
        }
        if unsafe { ioctl(file.as_raw_fd(), FBIOGET_FSCREENINFO, &mut finfo) } != 0 {
            return Err(format!("FBIOGET_FSCREENINFO gagal: {}", io::Error::last_os_error()));
        }

        // Unblank & paksa aktif (wajib untuk Qualcomm mdss_fb agar panel DSI menyala).
        unsafe { ioctl(file.as_raw_fd(), FBIOBLANK, 0 as c_int) };
        vinfo.activate = FB_ACTIVATE_FORCE;
        unsafe { ioctl(file.as_raw_fd(), FBIOPUT_VSCREENINFO, &mut vinfo) };

        let width = vinfo.xres;
        let height = vinfo.yres;
        let bpp = vinfo.bits_per_pixel;
        let stride = if finfo.line_length > 0 {
            finfo.line_length as usize
        } else {
            (width as usize) * ((bpp as usize).max(32) / 8)
        };
        let len = if finfo.smem_len > 0 {
            finfo.smem_len as usize
        } else {
            stride * (height as usize)
        };

        let ptr = unsafe {
            mmap(ptr::null_mut(), len, PROT_READ | PROT_WRITE, MAP_SHARED, file.as_raw_fd(), 0)
        };
        if ptr == (-1isize as *mut c_void) {
            return Err(format!("mmap /dev/fb0 gagal: {}", io::Error::last_os_error()));
        }

        Ok(Self {
            file,
            vinfo,
            width,
            height,
            bpp,
            stride,
            ptr: ptr as *mut u8,
            len,
        })
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    /// Akses langsung `/dev/fb0` sebagai `&mut [u32]` untuk direct blit 1x-copy (hanya saat 32bpp & stride rapat).
    #[allow(dead_code)]
    pub fn pixels_u32_mut(&mut self) -> Option<&mut [u32]> {
        let count = (self.width as usize).checked_mul(self.height as usize)?;
        let bytes = count.checked_mul(4)?;
        if self.bpp == 32
            && self.stride == (self.width as usize) * 4
            && (self.ptr as usize) % 4 == 0
            && self.len >= bytes
        {
            Some(unsafe { std::slice::from_raw_parts_mut(self.ptr as *mut u32, count) })
        } else {
            None
        }
    }

    #[allow(dead_code)]
    /// Lepas blanking panel (FB_BLANK_UNBLANK). Kernel CAF men-blank panel lewat
    /// fbcon/timeout MDP; backlight saja tidak cukup bila panel ikut blank.
    pub fn unblank(&self) {
        unsafe { ioctl(self.file.as_raw_fd(), FBIOBLANK, 0 as c_int) };
    }

    pub fn pan(&mut self) {
        // Lewati FBIOPAN_DISPLAY bila framebuffer single-buffered (yres_virtual <= yres).
        // Pada Qualcomm mdss_fb, FBIOPAN_DISPLAY WAJIB dipanggil agar panel DSI refresh.
        if self.vinfo.yres_virtual <= self.vinfo.yres && self.vinfo.xres_virtual <= self.vinfo.xres {
            return;
        }
        unsafe {
            ioctl(self.file.as_raw_fd(), FBIOPAN_DISPLAY, &mut self.vinfo);
        }
    }

    pub fn has_double_buffer(&self) -> bool {
        self.vinfo.yres_virtual >= self.vinfo.yres.saturating_mul(2)
            && self.len >= self.stride.saturating_mul(self.height as usize).saturating_mul(2)
    }

    /// True jika framebuffer mengharapkan urutan channel RGB(X) (R di offset 0, B di offset 16)
    /// sementara `Backbuffer` menyimpan BGRA (B di byte 0, R di byte 2).
    pub fn swap_rb(&self) -> bool {
        self.vinfo.red.offset == 0 && self.vinfo.blue.offset == 16
    }

    /// Slice ke halaman tersembunyi (backbuffer) untuk hardware double-buffer ping-pong (`0 ↔ height`).
    pub fn backbuffer_mut(&mut self) -> &mut [u8] {
        let page_bytes = self.stride.saturating_mul(self.height as usize);
        if self.has_double_buffer() {
            let next_page = if self.vinfo.yoffset == 0 { 1 } else { 0 };
            let off = next_page * page_bytes;
            let end = (off + page_bytes).min(self.len);
            unsafe { std::slice::from_raw_parts_mut(self.ptr.add(off), end - off) }
        } else {
            unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
        }
    }

    /// Ping-pong offset vertikal (`0 ↔ height`) pada framebuffer double-buffered.
    /// Hardware pointer flip di MDSS: nol tearing & menghilangkan stall di offset 0 yang sama!
    pub fn flip_buffer(&mut self) {
        if self.has_double_buffer() {
            self.vinfo.yoffset = if self.vinfo.yoffset == 0 {
                self.vinfo.yres
            } else {
                0
            };
        } else if self.vinfo.yres_virtual <= self.vinfo.yres && self.vinfo.xres_virtual <= self.vinfo.xres {
            return;
        }
        unsafe {
            ioctl(self.file.as_raw_fd(), FBIOPAN_DISPLAY, &mut self.vinfo);
        }
    }
}
