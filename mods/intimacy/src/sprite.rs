//! Fork: what the mod needs to draw by itself: pictures painted by Windows (GDI) into memory, and the game's own
//! script sprite call, made from one script of ours that `ViceHook.dll` runs. No graphics hook and no overlay.
//!
//! `scene_panel.rs` and `talk_ui.rs` share it, so there is one script for both.

use std::ffi::{CStr, c_void};
use std::sync::Mutex;

use crate::math::joaat32;

/// What VISE answers about a picture.
pub const OK: i32 = 0;
pub const FULL: i32 = 5;
pub const NOT_FOUND: i32 = 6;
pub const UNAVAILABLE: i32 = 7;

pub const N_DRAW: u64 = 0x9F47_B86C_D5A2_8148; // GRAPHICS::_DRAW_SCRIPT_SPRITE_WITH_UV
pub const N_IN_DICT: u64 = 0x4212_8CC4_5D5A_E796; // GRAPHICS::_IS_TEXTURE_IN_DICT
pub const N_FRAME: u64 = 0x030E_FF3E_8820_56A7; // MISC::GET_FRAME_COUNT

/// A picture has twice the pixels of a 1080-line screen, for larger ones.
pub const SCALE: f32 = 2.0;

/// A part of the picture, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Part {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A sprite as the game takes it: middle and size as a share of the screen, then the part of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub at: [f32; 4],
    pub uv: [f32; 4],
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Canvas {
    pub fn new(w: f32, h: f32) -> Self {
        let (w, h) = ((w * SCALE).ceil() as usize, (h * SCALE).ceil() as usize);
        // Clear white: a see-through edge never darkens the text.
        Self { w, h, px: [255u8, 255, 255, 0].repeat(w * h) }
    }

    /// Lays a colour over a pixel; colours are not multiplied by alpha.
    pub fn blend(&mut self, x: usize, y: usize, c: [u8; 3], a: f32) {
        if x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let p = &mut self.px[(y * self.w + x) * 4..][..4];
        let under = f32::from(p[3]) / 255.0 * (1.0 - a);
        let out = a + under;
        for i in 0..3 {
            p[i] = ((f32::from(c[i]) * a + f32::from(p[i]) * under) / out).round() as u8;
        }
        p[3] = (out * 255.0).round() as u8;
    }

    /// A box with round corners, in units.
    pub fn round_box(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
        let [x, y, w, h, r] = [x, y, w, h, r].map(|v| v * SCALE);
        for py in y as usize..(y + h).ceil() as usize {
            for px in x as usize..(x + w).ceil() as usize {
                let dx = ((px as f32 + 0.5 - (x + w / 2.0)).abs() - (w / 2.0 - r)).max(0.0);
                let dy = ((py as f32 + 0.5 - (y + h / 2.0)).abs() - (h / 2.0 - r)).max(0.0);
                let cover = (r + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                self.blend(px, py, c, a * cover);
            }
        }
    }

    /// Text with its middle at `cy`, starting at `x` (units).
    pub fn text(&mut self, ink: &Ink, x: f32, cy: f32, c: [u8; 3]) {
        let (x, y) = ((x * SCALE).round() as usize, (cy * SCALE - ink.h as f32 / 2.0).round().max(0.0) as usize);
        for (i, &v) in ink.cover.iter().enumerate() {
            if v != 0 {
                self.blend(x + i % ink.w, y + i / ink.w, c, f32::from(v) / 255.0);
            }
        }
    }
}

pub struct Ink {
    pub w: usize,
    pub h: usize,
    pub cover: Vec<u8>,
}

impl Ink {
    pub fn units(&self) -> f32 {
        self.w as f32 / SCALE
    }
}

/// A font by its Windows name, its size in units and its weight.
#[derive(Clone, Copy)]
pub struct Font {
    name: &'static str,
    size: f32,
    weight: i32,
}

impl Font {
    pub const fn new(name: &'static str, size: f32, weight: i32) -> Self {
        Self { name, size, weight }
    }
    /// The same letters, `k` times as big.
    pub fn times(self, k: f32) -> Self {
        Self { size: self.size * k, ..self }
    }
    #[cfg(test)]
    pub fn name(&self) -> &'static str {
        self.name
    }
}

pub use gdi::Pen;

/// The letters for Chinese, `None` when Windows has none: then what is painted stays in English.
fn chinese() -> Option<&'static str> {
    static NAME: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *NAME.get_or_init(|| {
        let found = gdi::Pen::chinese();
        tracing::info!("intimacy/sprite: Chinese written in {found:?}");
        found
    })
}
pub fn has_chinese() -> bool {
    chinese().is_some()
}
/// The same, while the mod is in Chinese.
pub fn chinese_now() -> Option<&'static str> {
    (crate::lang::current() == crate::lang::Lang::ZhHans).then(chinese).flatten()
}

mod gdi {
    use super::{Font, Ink, SCALE};
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::*;

    /// Windows' text drawing into memory. Never touches a window or the screen.
    pub struct Pen {
        dc: HDC,
        bitmap: HBITMAP,
        fonts: Vec<HFONT>,
        old: [HGDIOBJ; 2],
        bits: *mut u32,
    }
    /// Wide enough for the longest line anything here writes.
    const W: i32 = 2600;
    const H: i32 = 128;

    impl Pen {
        pub fn new(want: &[Font]) -> Result<Self, String> {
            // SAFETY: plain GDI calls on objects made here; `Drop` frees whatever was made.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                if dc.is_null() {
                    return Err("Windows gave no drawing context".into());
                }
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = W;
                info.bmiHeader.biHeight = -H;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                let mut pen = Self { dc, bitmap, fonts: Vec::new(), old: [std::ptr::null_mut(); 2], bits: bits.cast() };
                if bitmap.is_null() || bits.is_null() {
                    return Err("Windows gave no bitmap".into());
                }
                pen.old[0] = SelectObject(dc, bitmap);
                for font in want {
                    let mut f: LOGFONTW = std::mem::zeroed();
                    f.lfHeight = -((font.size * SCALE) as i32);
                    f.lfWeight = font.weight;
                    f.lfQuality = ANTIALIASED_QUALITY as _;
                    for (to, c) in f.lfFaceName.iter_mut().zip(font.name.encode_utf16()) {
                        *to = c;
                    }
                    let made = CreateFontIndirectW(&f);
                    if made.is_null() {
                        return Err("Windows gave no font".into());
                    }
                    pen.fonts.push(made);
                }
                pen.old[1] = SelectObject(dc, *pen.fonts.first().ok_or("no font asked for")?);
                SetTextColor(dc, 0x00FF_FFFF);
                SetBkColor(dc, 0);
                SetBkMode(dc, OPAQUE as _);
                Ok(pen)
            }
        }

        /// The font Windows really gives for `face`: it puts another one in the place of one it does not have.
        fn name(&self, face: usize) -> String {
            let mut name = [0u16; 64];
            // SAFETY: the length given is the buffer's.
            let n = unsafe {
                SelectObject(self.dc, self.fonts[face]);
                GetTextFaceW(self.dc, name.len() as i32, name.as_mut_ptr())
            };
            String::from_utf16_lossy(&name[..(n.max(1) as usize - 1).min(name.len())])
        }

        /// Whether it is really that font, and upright: with some of a family's files gone Windows gives its slanted one.
        pub fn is(&self, face: usize, name: &str) -> bool {
            let mut m: TEXTMETRICW = unsafe { std::mem::zeroed() };
            // SAFETY: `m` is ours.
            let ok = unsafe {
                SelectObject(self.dc, self.fonts[face]);
                GetTextMetricsW(self.dc, &mut m)
            };
            ok != 0 && m.tmItalic == 0 && self.name(face).eq_ignore_ascii_case(name)
        }

        /// Whether the font itself has every letter of `text`.
        pub(crate) fn has(&self, face: usize, text: &str) -> bool {
            let t: Vec<u16> = text.encode_utf16().collect();
            let mut glyphs = vec![0u16; t.len()];
            // SAFETY: as many places as letters.
            let n = unsafe {
                SelectObject(self.dc, self.fonts[face]);
                GetGlyphIndicesW(self.dc, t.as_ptr(), t.len() as i32, glyphs.as_mut_ptr(), GGI_MARK_NONEXISTING_GLYPHS)
            };
            n as usize == t.len() && !glyphs.contains(&0xFFFF)
        }

        /// The first font of Windows with Chinese letters. Its name may be another one there, so its letters are asked for.
        pub(super) fn chinese() -> Option<&'static str> {
            let names = ["Microsoft YaHei UI", "Microsoft YaHei", "SimHei", "SimSun"];
            names.into_iter().find(|&n| Pen::new(&[Font::new(n, 20.0, 400)]).is_ok_and(|p| p.has(0, "汉语说这谁")))
        }

        /// Room between letters, in pixels of the picture.
        pub fn space(&self, px: i32) {
            unsafe { SetTextCharacterExtra(self.dc, px) };
        }

        pub fn ink(&self, text: &str, face: usize) -> Result<Ink, String> {
            let t: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: `bits` is the W x H bitmap selected into `dc`; the size is cut to it.
            unsafe {
                SelectObject(self.dc, self.fonts[face]);
                std::slice::from_raw_parts_mut(self.bits, (W * H) as usize).fill(0);
                let mut size: SIZE = std::mem::zeroed();
                if GetTextExtentPoint32W(self.dc, t.as_ptr(), t.len() as i32, &mut size) == 0
                    || TextOutW(self.dc, 0, 0, t.as_ptr(), t.len() as i32) == 0
                {
                    return Err(format!("Windows could not draw '{text}'"));
                }
                let _ = GdiFlush();
                let (w, h) = (size.cx.clamp(1, W) as usize, size.cy.clamp(1, H) as usize);
                let bits = std::slice::from_raw_parts(self.bits, (W * H) as usize);
                let cover = (0..w * h).map(|i| (bits[i / w * W as usize + i % w] >> 8) as u8).collect();
                Ok(Ink { w, h, cover })
            }
        }
    }

    impl Drop for Pen {
        fn drop(&mut self) {
            // SAFETY: objects made in `new`, put out of use before they are deleted.
            unsafe {
                for o in self.old.into_iter().filter(|o| !o.is_null()) {
                    SelectObject(self.dc, o);
                }
                for &f in &self.fonts {
                    DeleteObject(f);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                DeleteDC(self.dc);
            }
        }
    }
}

/// The functions of `ViceHook.dll` used here.
#[derive(Clone, Copy)]
pub struct Hook {
    pub register: unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn()),
    pub wait: unsafe extern "C" fn(u32),
    pub init: unsafe extern "C" fn(u64),
    pub push: unsafe extern "C" fn(u64),
    pub call: unsafe extern "C" fn() -> *mut u64,
    /// A C++ bool: only the low byte means anything.
    pub exists: unsafe extern "C" fn(u64) -> u8,
}

impl Hook {
    pub fn find() -> Result<Self, String> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let name: Vec<u16> = "ViceHook.dll\0".encode_utf16().collect();
        let module = unsafe { GetModuleHandleW(name.as_ptr()) };
        if module.is_null() {
            return Err("ViceHook.dll is not loaded".into());
        }
        let get = |n: &CStr| {
            unsafe { GetProcAddress(module, n.as_ptr().cast()) }
                .map(|f| f as *const () as usize)
                .ok_or_else(|| format!("ViceHook.dll has no {}", n.to_string_lossy()))
        };
        // SAFETY: exported functions with these signatures in every ViceHook since 0.6.
        unsafe {
            Ok(Self {
                register: std::mem::transmute::<usize, unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn())>(get(c"scriptRegister")?),
                wait: std::mem::transmute::<usize, unsafe extern "C" fn(u32)>(get(c"scriptWait")?),
                init: std::mem::transmute::<usize, unsafe extern "C" fn(u64)>(get(c"nativeInit")?),
                push: std::mem::transmute::<usize, unsafe extern "C" fn(u64)>(get(c"nativePush64")?),
                call: std::mem::transmute::<usize, unsafe extern "C" fn() -> *mut u64>(get(c"nativeCall")?),
                exists: std::mem::transmute::<usize, unsafe extern "C" fn(u64) -> u8>(get(c"nativeExists")?),
            })
        }
    }

    /// Only from our script. `None` when the call gave no result.
    pub fn native(&self, hash: u64, args: &[u64]) -> Option<u64> {
        unsafe {
            (self.init)(hash);
            args.iter().for_each(|&a| (self.push)(a));
            let r = (self.call)();
            (!r.is_null()).then(|| r.read_unaligned())
        }
    }

    /// The same for what comes in two words: the game's number for a thing of the world.
    pub fn native2(&self, hash: u64, args: &[u64]) -> Option<[u64; 2]> {
        unsafe {
            (self.init)(hash);
            args.iter().for_each(|&a| (self.push)(a));
            let r = (self.call)();
            // The answer of ViceHook has room for a vector.
            (!r.is_null()).then(|| r.cast::<[u64; 2]>().read_unaligned())
        }
    }

    /// Draws part of the picture `name`, whose key is `key`. `alpha` is 0 to 1.
    pub fn draw(&self, key: u64, name: &str, s: &Sprite, alpha: f32) -> bool {
        let f = |v: f32| u64::from(v.to_bits());
        let [x, y, w, h] = s.at.map(f);
        let [u1, v1, u2, v2] = s.uv.map(f);
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u64;
        self.native(N_DRAW, &[key, u64::from(joaat32(name)), x, y, w, h, 0, 255, 255, 255, a, u1, v1, u2, v2]).is_some()
    }

    pub fn knows(&self, hash: u64) -> bool {
        unsafe { (self.exists)(hash) != 0 }
    }
}

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

pub fn hook() -> Option<Hook> {
    *HOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Hands our script to ViceHook, once.
pub fn start() -> Result<Hook, String> {
    if let Some(h) = hook() {
        return Ok(h);
    }
    let hook = Hook::find()?;
    for n in [N_DRAW, N_IN_DICT, N_FRAME] {
        if !hook.knows(n) {
            return Err(format!("ViceHook does not know the game function {n:#018x}"));
        }
    }
    let module = own_module()?;
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    unsafe { (hook.register)(module, script) };
    tracing::info!("intimacy/sprite: script handed to ViceHook");
    Ok(hook)
}

#[cfg(test)]
pub fn sim_hook(h: Option<Hook>) {
    *HOOK.lock().unwrap() = h;
}

fn own_module() -> Result<*mut c_void, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
    };
    let mut m = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let ok = unsafe { GetModuleHandleExW(flags, script as *const () as *const u16, &mut m) };
    if ok == 0 || m.is_null() { Err("Windows does not know our own module".into()) } else { Ok(m) }
}

/// Our script. ViceHook runs it on the game's script thread; it never returns.
unsafe extern "C" fn script() {
    let Some(hook) = hook() else { return };
    loop {
        let panel = std::panic::catch_unwind(|| crate::scene_panel::script_step(crate::now_ms())).unwrap_or_else(|_| {
            crate::scene_panel::fail("our script broke");
            1_000
        });
        let car = std::panic::catch_unwind(|| crate::car_box::script_step(crate::now_ms())).unwrap_or(1_000);
        let stop = std::panic::catch_unwind(|| crate::stop_box::script_step(crate::now_ms())).unwrap_or(1_000);
        let talk = std::panic::catch_unwind(|| crate::talk_ui::script_step(crate::now_ms())).unwrap_or_else(|_| {
            crate::talk_ui::script_broke();
            1_000
        });
        let client = std::panic::catch_unwind(|| crate::client_notice::script_step(crate::now_ms())).unwrap_or(1_000);
        let _ = std::panic::catch_unwind(|| crate::contact_texts::script_step(&hook, crate::now_ms()));
        let line = std::panic::catch_unwind(|| crate::notices::script_step(crate::now_ms())).unwrap_or(1_000);
        let page = std::panic::catch_unwind(|| crate::fappages_screen::script_step(crate::now_ms())).unwrap_or_else(|_| {
            crate::fappages_screen::broke();
            0
        });
        // F0-d: draw fluid sprites from the script thread.
        let _ = std::panic::catch_unwind(|| crate::climax_fluid_probe::script_draw(&hook, crate::now_ms()));
        let rhythm = std::panic::catch_unwind(|| crate::cadence::draw(&hook, crate::now_ms())).unwrap_or(100);
        unsafe { (hook.wait)(rhythm.min(panel).min(car).min(stop).min(talk).min(client).min(line).min(page)) };
    }
}

/// An uncompressed PNG.
#[cfg(test)]
pub fn png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let raw: Vec<u8> = rgb.chunks(w * 3).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect();
    let mut z = vec![0x78, 1];
    let n = raw.chunks(65_535).count();
    for (i, c) in raw.chunks(65_535).enumerate() {
        z.push(u8::from(i + 1 == n));
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &x| {
        let a = (a + u32::from(x)) % 65_521;
        (a, (b + a) % 65_521)
    });
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [kind, data].concat();
        let crc = !body.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
        out.extend(body);
        out.extend(crc.to_be_bytes());
    };
    let head = [&(w as u32).to_be_bytes()[..], &(h as u32).to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}
