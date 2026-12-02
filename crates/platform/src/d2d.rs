//! Direct2D + DirectWrite through hand-declared COM vtables.
//!
//! windows-sys ships no Direct2D/DirectWrite bindings (they are COM
//! interfaces, not flat C APIs), so the handful of interfaces this app
//! needs are declared here by vtable index — every slot counted against
//! the SDK headers (`d2d1.h`, `dwrite.h`). All `unsafe` in the workspace
//! lives in this crate; callers get the small safe wrappers below.
//!
//! The indices below were extracted mechanically from the MinGW-w64
//! `d2d1.h` / `dwrite.h` vtable structs (2026-12-01). Two hand-counted
//! maps shipped wrong before that (v0.2.0 blank window, v0.2.3 crash),
//! so do not re-derive these by hand.
//!
//! Vtable index maps (IUnknown is always 0=QueryInterface, 1=AddRef,
//! 2=Release):
//! - ID2D1Factory: 14 = CreateHwndRenderTarget.
//! - ID2D1RenderTarget (after GetFactory=3): 8 = CreateSolidColorBrush,
//!   15 = DrawLine, 16 = DrawRectangle, 17 = FillRectangle,
//!   20 = DrawEllipse, 21 = FillEllipse, 26 = DrawBitmap, 27 = DrawText,
//!   28 = DrawTextLayout, 47 = Clear, 48 = BeginDraw, 49 = EndDraw,
//!   53 = GetSize. ID2D1HwndRenderTarget adds 57 = CheckWindowState,
//!   58 = Resize.
//! - ID2D1SolidColorBrush (Brush: 4..7): 8 = SetColor.
//! - IDWriteFactory: 15 = CreateTextFormat, 18 = CreateTextLayout.
//! - IDWriteTextLayout (TextFormat ends at 27): 28 = SetMaxWidth,
//!   29 = SetMaxHeight, 60 = GetMetrics, 64 = HitTestPoint,
//!   65 = HitTestTextPosition.

#![cfg(windows)]

use std::ffi::c_void;
use std::ptr;

pub type Hresult = i32;
pub const S_OK: Hresult = 0;
/// D2DERR_RECREATE_TARGET — the render target must be rebuilt.
pub const D2DERR_RECREATE_TARGET: Hresult = 0x8899_0006u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub const IID_ID2D1_FACTORY: Guid = Guid {
    data1: 0x0615_2247,
    data2: 0x6f50,
    data3: 0x465a,
    data4: [0x92, 0x45, 0x11, 0x8b, 0xfd, 0x3b, 0x60, 0x07],
};
pub const IID_IDWRITE_FACTORY: Guid = Guid {
    data1: 0xb859_ee5a,
    data2: 0xd838,
    data3: 0x4b5b,
    data4: [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48],
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ColorF {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl ColorF {
    pub const fn rgb(r: f32, g: f32, b: f32) -> ColorF {
        ColorF { r, g, b, a: 1.0 }
    }
    pub fn from_hex(hex: u32) -> ColorF {
        ColorF::rgb(
            ((hex >> 16) & 0xff) as f32 / 255.0,
            ((hex >> 8) & 0xff) as f32 / 255.0,
            (hex & 0xff) as f32 / 255.0,
        )
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point2F {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> RectF {
        RectF {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn width(&self) -> f32 {
        self.right - self.left
    }
    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SizeU {
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SizeF {
    width: f32,
    height: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PixelFormat {
    format: u32, // DXGI_FORMAT
    alpha_mode: u32,
}
const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
const D2D1_ALPHA_MODE_PREMULTIPLIED: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct RenderTargetProps {
    r#type: u32,
    pixel_format: PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
    usage: u32,
    min_level: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HwndRenderTargetProps {
    hwnd: isize,
    pixel_size: SizeU,
    present_options: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TextMetrics {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub width_including_trailing_whitespace: f32,
    pub height: f32,
    pub layout_width: f32,
    pub layout_height: f32,
    pub max_bidi_reordering_depth: u32,
    pub line_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct HitTestMetrics {
    pub text_position: u32,
    pub length: u32,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub bidi_level: u32,
    pub is_text: i32,
    pub is_trailing_hit: i32,
}

#[link(name = "d2d1")]
extern "system" {
    fn D2D1CreateFactory(
        factory_type: u32,
        riid: &Guid,
        options: *const c_void,
        factory: *mut *mut c_void,
    ) -> Hresult;
}

#[link(name = "dwrite")]
extern "system" {
    fn DWriteCreateFactory(factory_type: u32, riid: &Guid, factory: *mut *mut c_void) -> Hresult;
}

/// Fetch vtable slot `idx` of a COM object and transmute it to `F`.
/// The caller guarantees the index matches the interface's SDK layout.
unsafe fn slot<F>(obj: *mut c_void, idx: usize) -> F {
    let vtbl = *(obj as *const *const *const c_void);
    std::mem::transmute_copy(&*vtbl.add(idx))
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = slot(obj, 2);
        f(obj);
    }
}

fn check(hr: Hresult) -> Result<(), String> {
    if hr == S_OK {
        Ok(())
    } else {
        Err(format!(
            "Direct2D/DirectWrite call failed (HRESULT 0x{:08x})",
            hr as u32
        ))
    }
}

/// Owns the two factories. Create once at startup.
pub struct D2d {
    factory: *mut c_void,
    write_factory: *mut c_void,
}

impl D2d {
    pub fn new() -> Result<D2d, String> {
        unsafe {
            let mut factory: *mut c_void = ptr::null_mut();
            check(D2D1CreateFactory(
                0, // D2D1_FACTORY_TYPE_SINGLE_THREADED
                &IID_ID2D1_FACTORY,
                ptr::null(),
                &mut factory,
            ))?;
            let mut write_factory: *mut c_void = ptr::null_mut();
            check(DWriteCreateFactory(
                0, // DWRITE_FACTORY_TYPE_SHARED
                &IID_IDWRITE_FACTORY,
                &mut write_factory,
            ))?;
            Ok(D2d {
                factory,
                write_factory,
            })
        }
    }

    pub fn create_render_target(
        &self,
        hwnd: isize,
        width: u32,
        height: u32,
    ) -> Result<Target, String> {
        unsafe {
            let props = RenderTargetProps {
                r#type: 0,
                pixel_format: PixelFormat {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alpha_mode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpi_x: 0.0,
                dpi_y: 0.0,
                usage: 0,
                min_level: 0,
            };
            let hwnd_props = HwndRenderTargetProps {
                hwnd,
                pixel_size: SizeU { width, height },
                present_options: 0,
            };
            let mut target: *mut c_void = ptr::null_mut();
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const RenderTargetProps,
                *const HwndRenderTargetProps,
                *mut *mut c_void,
            ) -> Hresult = slot(self.factory, 14);
            check(f(self.factory, &props, &hwnd_props, &mut target))?;
            Ok(Target { obj: target })
        }
    }

    /// Create a text format: family name, size in DIPs, weight
    /// (400 = normal, 700 = bold), locale "en-us".
    pub fn text_format(&self, family: &str, size: f32, bold: bool) -> Result<TextFormat, String> {
        let family_w: Vec<u16> = family.encode_utf16().chain(Some(0)).collect();
        let locale_w: Vec<u16> = "en-us".encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut format: *mut c_void = ptr::null_mut();
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16,
                *mut c_void,
                u32,
                u32,
                u32,
                f32,
                *const u16,
                *mut *mut c_void,
            ) -> Hresult = slot(self.write_factory, 15);
            check(f(
                self.write_factory,
                family_w.as_ptr(),
                ptr::null_mut(),
                if bold { 700 } else { 400 },
                0, // DWRITE_FONT_STYLE_NORMAL
                5, // DWRITE_FONT_STRETCH_NORMAL
                size,
                locale_w.as_ptr(),
                &mut format,
            ))?;
            // Left-align, top-align, wrap on.
            let set_align: unsafe extern "system" fn(*mut c_void, u32) -> Hresult = slot(format, 3);
            let _ = set_align(format, 0); // DWRITE_TEXT_ALIGNMENT_LEADING
            Ok(TextFormat { obj: format })
        }
    }

    pub fn text_layout(
        &self,
        text: &str,
        format: &TextFormat,
        max_width: f32,
        max_height: f32,
    ) -> Result<TextLayout, String> {
        let text_w: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let mut layout: *mut c_void = ptr::null_mut();
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16,
                u32,
                *mut c_void,
                f32,
                f32,
                *mut *mut c_void,
            ) -> Hresult = slot(self.write_factory, 18);
            check(f(
                self.write_factory,
                text_w.as_ptr(),
                text_w.len() as u32,
                format.obj,
                max_width,
                max_height,
                &mut layout,
            ))?;
            Ok(TextLayout { obj: layout })
        }
    }
}

impl Drop for D2d {
    fn drop(&mut self) {
        unsafe {
            release(self.factory);
            release(self.write_factory);
        }
    }
}

pub struct TextFormat {
    obj: *mut c_void,
}

impl TextFormat {
    pub fn set_alignment(&self, center: bool) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, u32) -> Hresult = slot(self.obj, 3);
            let _ = f(self.obj, if center { 2 } else { 0 });
        }
    }
    /// DWRITE_WORD_WRAPPING: 0 = wrap, 1 = no wrap.
    pub fn set_word_wrapping(&self, wrap: bool) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, u32) -> Hresult = slot(self.obj, 5);
            let _ = f(self.obj, if wrap { 0 } else { 1 });
        }
    }
}

impl Drop for TextFormat {
    fn drop(&mut self) {
        unsafe { release(self.obj) }
    }
}

pub struct TextLayout {
    obj: *mut c_void,
}

impl TextLayout {
    pub fn set_max_width(&self, width: f32) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, f32) -> Hresult = slot(self.obj, 28);
            let _ = f(self.obj, width);
        }
    }
    pub fn set_max_height(&self, height: f32) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, f32) -> Hresult = slot(self.obj, 29);
            let _ = f(self.obj, height);
        }
    }
    pub fn metrics(&self) -> TextMetrics {
        unsafe {
            let mut m = TextMetrics::default();
            let f: unsafe extern "system" fn(*mut c_void, *mut TextMetrics) -> Hresult =
                slot(self.obj, 60);
            let _ = f(self.obj, &mut m);
            m
        }
    }
    /// Hit-test a point (in layout coordinates). Returns
    /// (text position, is trailing hit).
    pub fn hit_test_point(&self, x: f32, y: f32) -> (u32, bool) {
        unsafe {
            let mut trailing: i32 = 0;
            let mut inside: i32 = 0;
            let mut metrics = HitTestMetrics::default();
            let f: unsafe extern "system" fn(
                *mut c_void,
                f32,
                f32,
                *mut i32,
                *mut i32,
                *mut HitTestMetrics,
            ) -> Hresult = slot(self.obj, 64);
            let _ = f(self.obj, x, y, &mut trailing, &mut inside, &mut metrics);
            (
                metrics.text_position + if trailing != 0 { metrics.length } else { 0 },
                trailing != 0,
            )
        }
    }
    /// Caret rectangle for a text position: (x, y, height).
    pub fn caret_rect(&self, position: u32, trailing: bool) -> (f32, f32, f32) {
        unsafe {
            let mut x = 0f32;
            let mut y = 0f32;
            let mut metrics = HitTestMetrics::default();
            let f: unsafe extern "system" fn(
                *mut c_void,
                u32,
                i32,
                *mut f32,
                *mut f32,
                *mut HitTestMetrics,
            ) -> Hresult = slot(self.obj, 65);
            let _ = f(
                self.obj,
                position,
                trailing as i32,
                &mut x,
                &mut y,
                &mut metrics,
            );
            (x, y, metrics.height)
        }
    }
}

/// An HWND render target plus a reusable solid brush.
pub struct Target {
    obj: *mut c_void,
}

impl Target {
    pub fn resize(&self, width: u32, height: u32) {
        unsafe {
            let size = SizeU { width, height };
            let f: unsafe extern "system" fn(*mut c_void, *const SizeU) -> Hresult =
                slot(self.obj, 58);
            let _ = f(self.obj, &size);
        }
    }
    pub fn size(&self) -> (f32, f32) {
        unsafe {
            // GetSize returns D2D1_SIZE_F by value (packed into a register
            // pair on x64 per the Windows ABI).
            let f: unsafe extern "system" fn(*mut c_void) -> SizeF = slot(self.obj, 53);
            let s = f(self.obj);
            (s.width, s.height)
        }
    }
    pub fn begin(&self) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) = slot(self.obj, 48);
            f(self.obj);
        }
    }
    /// Returns Err(D2DERR_RECREATE_TARGET) when the target must be rebuilt.
    pub fn end(&self) -> Result<(), Hresult> {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut u64, *mut u64) -> Hresult =
                slot(self.obj, 49);
            let hr = f(self.obj, ptr::null_mut(), ptr::null_mut());
            if hr == S_OK {
                Ok(())
            } else {
                Err(hr)
            }
        }
    }
    pub fn clear(&self, color: ColorF) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const ColorF) = slot(self.obj, 47);
            f(self.obj, &color);
        }
    }
    fn brush(&self, color: ColorF) -> Result<*mut c_void, String> {
        unsafe {
            let mut brush: *mut c_void = ptr::null_mut();
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const ColorF,
                *const c_void,
                *mut *mut c_void,
            ) -> Hresult = slot(self.obj, 8);
            check(f(self.obj, &color, ptr::null(), &mut brush))?;
            Ok(brush)
        }
    }
    fn with_brush(&self, color: ColorF, draw: impl FnOnce(*mut c_void)) {
        if let Ok(brush) = self.brush(color) {
            draw(brush);
            unsafe { release(brush) };
        }
    }
    pub fn fill_rect(&self, rect: RectF, color: ColorF) {
        self.with_brush(color, |brush| unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const RectF, *mut c_void) =
                slot(self.obj, 17);
            f(self.obj, &rect, brush);
        });
    }
    pub fn draw_rect(&self, rect: RectF, color: ColorF, stroke: f32) {
        self.with_brush(color, |brush| unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const RectF,
                *mut c_void,
                f32,
                *mut c_void,
            ) = slot(self.obj, 16);
            f(self.obj, &rect, brush, stroke, ptr::null_mut());
        });
    }
    pub fn draw_line(&self, a: Point2F, b: Point2F, color: ColorF, stroke: f32) {
        self.with_brush(color, |brush| unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                Point2F,
                Point2F,
                *mut c_void,
                f32,
                *mut c_void,
            ) = slot(self.obj, 15);
            f(self.obj, a, b, brush, stroke, ptr::null_mut());
        });
    }
    pub fn fill_ellipse(&self, center: Point2F, rx: f32, ry: f32, color: ColorF) {
        self.with_brush(color, |brush| unsafe {
            #[repr(C)]
            struct Ellipse {
                point: Point2F,
                radius_x: f32,
                radius_y: f32,
            }
            let e = Ellipse {
                point: center,
                radius_x: rx,
                radius_y: ry,
            };
            let f: unsafe extern "system" fn(*mut c_void, *const Ellipse, *mut c_void) =
                slot(self.obj, 21);
            f(self.obj, &e, brush);
        });
    }
    /// Draw text inside `rect` with a text format (wrapping per format).
    pub fn draw_text(&self, text: &str, format: &TextFormat, rect: RectF, color: ColorF) {
        let text_w: Vec<u16> = text.encode_utf16().collect();
        self.with_brush(color, |brush| unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16,
                u32,
                *mut c_void,
                *const RectF,
                *mut c_void,
                u32,
                u32,
            ) = slot(self.obj, 27);
            f(
                self.obj,
                text_w.as_ptr(),
                text_w.len() as u32,
                format.obj,
                &rect,
                brush,
                0,
                0,
            );
        });
    }
    /// Draw a prebuilt layout at (x, y) — used by the editor for caret work.
    pub fn draw_layout(&self, layout: &TextLayout, x: f32, y: f32, color: ColorF) {
        self.with_brush(color, |brush| unsafe {
            let origin = Point2F { x, y };
            let f: unsafe extern "system" fn(*mut c_void, Point2F, *mut c_void, *mut c_void, u32) =
                slot(self.obj, 28);
            f(self.obj, origin, layout.obj, brush, 0);
        });
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        unsafe { release(self.obj) }
    }
}
