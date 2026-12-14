//! Runtime 1 exports raylib 6.0 and 6.2 side by side. Bind only the 6.0 ABI.
use libloading::Library;
use std::{
    collections::BTreeSet,
    ffi::{c_char, c_void, CString},
    path::PathBuf,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Color(u8, u8, u8, u8);
impl Color {
    pub const fn rgb(c: u32) -> Self {
        Self((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
    }
    pub fn alpha(self, a: f32) -> Self {
        Self(self.0, self.1, self.2, (a * 255.) as u8)
    }
    pub fn mix(self, b: Self, t: f32) -> Self {
        let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
        Self(f(self.0, b.0), f(self.1, b.1), f(self.2, b.2), 255)
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Point(f32, f32);
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect(f32, f32, f32, f32);
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Texture {
    id: u32,
    width: i32,
    height: i32,
    mipmaps: i32,
    format: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Font {
    base_size: i32,
    count: i32,
    padding: i32,
    texture: Texture,
    rects: *mut Rect,
    glyphs: *mut c_void,
}

// The library outlives every pointer and all owned fonts. No pointer is used
// after CloseWindow or outside the main thread. Types match raylib.h 6.0.
macro_rules! bindings {
    ($( $name:ident ($($arg:ty),*) $(-> $ret:ty)?; )*) => {
        #[allow(non_snake_case)]
        struct Api {
            _lib:Library,
            $($name:unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl Api {
            unsafe fn load() -> Result<Self,libloading::Error> {
                let lib = Library::new(if cfg!(target_os="macos") { "libraylib.600.dylib" } else { "libraylib.so.600" })?;
                Ok(Self { $($name:*lib.get(concat!(stringify!($name),"\0").as_bytes())?,)* _lib:lib })
            }
        }
    }
}

bindings! {
    SetTraceLogLevel(i32); SetConfigFlags(u32); SetTargetFPS(i32); SetExitKey(i32);
    InitWindow(i32,i32,*const c_char); IsWindowReady()->bool; WindowShouldClose()->bool;
    SetWindowMinSize(i32,i32); GetScreenWidth()->i32; GetScreenHeight()->i32;
    IsWindowFocused()->bool; CloseWindow(); BeginDrawing(); EndDrawing(); ClearBackground(Color);
    IsKeyDown(i32)->bool; IsKeyPressed(i32)->bool; GetMousePosition()->Point;
    IsMouseButtonDown(i32)->bool; IsMouseButtonPressed(i32)->bool; GetMouseWheelMove()->f32;
    DrawTriangle(Point,Point,Point,Color); DrawRectangleRounded(Rect,f32,i32,Color);
    DrawLineEx(Point,Point,f32,Color); DrawCircleV(Point,f32,Color);
    LoadFontEx(*const c_char,i32,*const i32,i32)->Font; IsFontValid(Font)->bool;
    UnloadFont(Font); GetFontDefault()->Font; SetTextureFilter(Texture,i32);
    DrawTextEx(Font,*const c_char,Point,f32,f32,Color); MeasureTextEx(Font,*const c_char,f32,f32)->Point;
}

pub struct Ray {
    api: Api,
    paths: [CString; 2],
    fonts: [Font; 2],
    points: BTreeSet<i32>,
    scale: f32,
    pub w: f32,
    pub h: f32,
}

const FONTS:&str = "GizletSans unavailable. Update Gizlet Runtime 1 or set GIZLET_FONT_DIR. / 请更新 Gizlet Runtime 1 字库。";

impl Ray {
    pub fn open(hidden: bool) -> Result<Self, &'static str> {
        let dir = std::env::var_os("GIZLET_FONT_DIR")
            .map(PathBuf::from)
            .ok_or(FONTS)?;
        let path = |name: &str| {
            let p = dir.join(name);
            if !p.is_file() {
                return Err(FONTS);
            }
            CString::new(p.as_os_str().as_encoded_bytes()).map_err(|_| FONTS)
        };
        let paths = [
            path("GizletSans-Regular.ttf")?,
            path("GizletSans-Bold.ttf")?,
        ];
        let drm =
            cfg!(target_os = "linux") && !hidden && std::env::var_os("GIZLET_SERVICE_ID").is_some();
        unsafe {
            let api = Api::load().map_err(|_| {
                "Gizlet Runtime 1 requires raylib 6.0. / 请安装带有 raylib 6.0 的 Runtime 1。"
            })?;
            (api.SetTraceLogLevel)(7); // LOG_NONE. Never log paths or text drawn by raylib.
                                       // On desktop allow resizing and HiDPI. Keep rendering while minimized
                                       // so loss of focus cancels a hold even across a long suspension.
            (api.SetConfigFlags)(if hidden {
                0x80 | 0x20
            } else if drm {
                0x40
            } else {
                0x04 | 0x20 | 0x100 | 0x2000
            });
            let (w, h) = if drm { (0, 0) } else { (640, 480) };
            (api.InitWindow)(w, h, c"Clash".as_ptr());
            if !(api.IsWindowReady)() {
                return Err("Could not open display. / 无法开启显示。");
            }
            if !drm {
                (api.SetWindowMinSize)(480, 360);
            }
            (api.SetExitKey)(0);
            (api.SetTargetFPS)(60);
            let mut ray = Self {
                api,
                paths,
                fonts: [Font::default(); 2],
                points: BTreeSet::new(),
                scale: 1.,
                w: 640.,
                h: 480.,
            };
            ray.resize();
            Ok(ray)
        }
    }
    pub fn resize(&mut self) {
        let (w, h) = unsafe {
            (
                (self.api.GetScreenWidth)().max(1) as f32,
                (self.api.GetScreenHeight)().max(1) as f32,
            )
        };
        self.scale = (w / 640.).min(h / 480.);
        self.w = w / self.scale;
        self.h = h / self.scale;
    }
    pub fn closed(&self) -> bool {
        unsafe { (self.api.WindowShouldClose)() }
    }
    pub fn focused(&self) -> bool {
        unsafe { (self.api.IsWindowFocused)() }
    }
    pub fn down(&self, code: i32) -> bool {
        unsafe { (self.api.IsKeyDown)(code) }
    }
    pub fn pressed(&self, code: i32) -> bool {
        unsafe { (self.api.IsKeyPressed)(code) }
    }
    pub fn mouse(&self) -> (f32, f32, bool, bool, f32) {
        unsafe {
            let Point(x, y) = (self.api.GetMousePosition)();
            (
                x / self.scale,
                y / self.scale,
                (self.api.IsMouseButtonPressed)(0),
                (self.api.IsMouseButtonDown)(0),
                (self.api.GetMouseWheelMove)(),
            )
        }
    }

    // Rebuild before BeginDrawing: unloading a font mid-batch would invalidate
    // queued glyphs. Evict old codepoints when scrolling large imported lists.
    pub fn begin(&mut self, visible: &str) -> Result<(), &'static str> {
        let size = if self.scale > 1.25 { 64 } else { 40 };
        let used = || {
            visible
                .chars()
                .filter(|c| !c.is_control())
                .map(|c| c as i32)
        };
        if self.fonts[0].base_size != size || !used().all(|c| self.points.contains(&c)) {
            if self.points.len() > 768 {
                self.points.clear();
            }
            self.points.extend(32..127); // Includes the '?' fallback and keyboard pages.
            self.points.insert('…' as i32);
            self.points.extend(used());
            let chars: Vec<i32> = self.points.iter().copied().collect();
            for (font, path) in self.fonts.iter_mut().zip(&self.paths) {
                unsafe {
                    let loaded = (self.api.LoadFontEx)(
                        path.as_ptr(),
                        size,
                        chars.as_ptr(),
                        chars.len() as i32,
                    );
                    if !(self.api.IsFontValid)(loaded)
                        || loaded.texture.id == 0
                        || loaded.texture.id == (self.api.GetFontDefault)().texture.id
                    {
                        return Err(FONTS);
                    }
                    (self.api.SetTextureFilter)(loaded.texture, 1); // bilinear downscaling
                    if font.texture.id != 0 {
                        (self.api.UnloadFont)(*font);
                    }
                    *font = loaded;
                }
            }
        }
        unsafe {
            (self.api.BeginDrawing)();
            (self.api.ClearBackground)(Color::rgb(0));
        }
        Ok(())
    }
    pub fn end(&self) {
        unsafe {
            (self.api.EndDrawing)();
        }
    }
    #[cfg(debug_assertions)]
    pub fn capture(&self, file: &str) -> Result<(), &'static str> {
        // Debug-only synthetic frames. The normal display never takes a screenshot.
        unsafe {
            let flush = self
                .api
                ._lib
                .get::<unsafe extern "C" fn()>(b"rlDrawRenderBatchActive\0")
                .map_err(|_| "No rlgl support")?;
            let shot = self
                .api
                ._lib
                .get::<unsafe extern "C" fn(*const c_char)>(b"TakeScreenshot\0")
                .map_err(|_| "No screenshot support")?;
            flush();
            shot(CString::new(file).map_err(|_| "Bad filename")?.as_ptr());
        }
        if !std::path::Path::new(file).is_file() {
            return Err("Failed to save preview");
        }
        Ok(())
    }
    fn point(&self, (x, y): (f32, f32)) -> Point {
        Point(x * self.scale, y * self.scale)
    }
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, c: Color) {
        let s = self.scale;
        unsafe {
            (self.api.DrawRectangleRounded)(
                Rect(x * s, y * s, w * s, h * s),
                2. * radius / w.min(h),
                16,
                c,
            );
        }
    }
    pub fn triangle(&self, a: (f32, f32), mut b: (f32, f32), mut c: (f32, f32), color: Color) {
        if (b.0 - a.0) * (c.1 - a.1) > (b.1 - a.1) * (c.0 - a.0) {
            std::mem::swap(&mut b, &mut c);
        }
        unsafe {
            (self.api.DrawTriangle)(self.point(a), self.point(b), self.point(c), color);
        }
    }
    pub fn stroke(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        unsafe {
            (self.api.DrawLineEx)(self.point(a), self.point(b), width * self.scale, c);
            (self.api.DrawCircleV)(self.point(b), width * self.scale * 0.5, c);
        }
    }
    pub fn measure(&self, t: &str, size: f32, bold: bool) -> f32 {
        let Ok(s) = CString::new(t) else { return 0. };
        unsafe {
            (self.api.MeasureTextEx)(self.fonts[bold as usize], s.as_ptr(), size * self.scale, 0.).0
                / self.scale
        }
    }
    pub fn text(&self, t: &str, x: f32, mid: f32, size: f32, bold: bool, c: Color) {
        let Ok(s) = CString::new(t) else {
            return;
        };
        let p = self.point((x, mid - size / 2.));
        unsafe {
            (self.api.DrawTextEx)(
                self.fonts[bold as usize],
                s.as_ptr(),
                Point(p.0.round(), p.1.round()),
                size * self.scale,
                0.,
                c,
            );
        }
    }
}
impl Drop for Ray {
    fn drop(&mut self) {
        unsafe {
            for font in self.fonts {
                if font.texture.id != 0 {
                    (self.api.UnloadFont)(font);
                }
            }
            (self.api.CloseWindow)();
        }
    }
}
