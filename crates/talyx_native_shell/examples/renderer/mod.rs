// Linux Mesa/EGL surfaceless pbuffer harness: renders actual egui FullOutput using egui_glow.
// No display socket, browser, image generation, or mock. Output only from actual paint stream.
use eframe::egui;
use egui_glow::{
    Painter,
    glow::{self, HasContext},
};
use libloading::Library;
use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
    ptr,
    sync::Arc,
};

type Ptr = *mut c_void;
type EglDisplay = Ptr;
type EglConfig = Ptr;
type EglSurface = Ptr;
type EglContext = Ptr;

pub struct Capture {
    _egl: Library,
    gl: Arc<glow::Context>,
    painter: Painter,
    display: EglDisplay,
    surface: EglSurface,
    context: EglContext,
    width: u32,
    height: u32,
}
impl Capture {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        // SAFETY: loaded native EGL ABI, using valid EGL handles on this thread.
        unsafe {
            let egl = Library::new("libEGL.so.1").map_err(|e| e.to_string())?;
            let platform = *egl
                .get::<unsafe extern "C" fn(u32, Ptr, *const isize) -> EglDisplay>(
                    b"eglGetPlatformDisplay\0",
                )
                .map_err(|e| e.to_string())?;
            let init = *egl
                .get::<unsafe extern "C" fn(EglDisplay, *mut i32, *mut i32) -> u32>(
                    b"eglInitialize\0",
                )
                .unwrap();
            let bind = *egl
                .get::<unsafe extern "C" fn(u32) -> u32>(b"eglBindAPI\0")
                .unwrap();
            let choose =
                *egl.get::<unsafe extern "C" fn(
                    EglDisplay,
                    *const i32,
                    *mut EglConfig,
                    i32,
                    *mut i32,
                ) -> u32>(b"eglChooseConfig\0")
                    .unwrap();
            let pbuffer = *egl
                .get::<unsafe extern "C" fn(EglDisplay, EglConfig, *const i32) -> EglSurface>(
                    b"eglCreatePbufferSurface\0",
                )
                .unwrap();
            let context_fn =
                *egl.get::<unsafe extern "C" fn(
                    EglDisplay,
                    EglConfig,
                    EglContext,
                    *const i32,
                ) -> EglContext>(b"eglCreateContext\0")
                    .unwrap();
            let make = *egl
                .get::<unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> u32>(
                    b"eglMakeCurrent\0",
                )
                .unwrap();
            let proc_addr = *egl
                .get::<unsafe extern "C" fn(*const c_char) -> *const c_void>(b"eglGetProcAddress\0")
                .unwrap();
            let error = *egl
                .get::<unsafe extern "C" fn() -> i32>(b"eglGetError\0")
                .unwrap();
            let display = platform(0x31dd, ptr::null_mut(), ptr::null());
            let mut major = 0;
            let mut minor = 0;
            if display.is_null() || init(display, &mut major, &mut minor) == 0 {
                return Err(format!("eglInitialize 0x{:x}", error()));
            }
            if bind(0x30a2) == 0 {
                return Err("eglBindAPI OpenGL".into());
            }
            let attrs = [
                0x3033, 1, 0x3040, 8, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3038,
            ];
            let mut config = ptr::null_mut();
            let mut found = 0;
            if choose(display, attrs.as_ptr(), &mut config, 1, &mut found) == 0 || found == 0 {
                return Err("No EGL RGBA pbuffer config".into());
            }
            let surface = pbuffer(
                display,
                config,
                [0x3057, width as i32, 0x3056, height as i32, 0x3038].as_ptr(),
            );
            if surface.is_null() {
                return Err(format!("eglCreatePbufferSurface 0x{:x}", error()));
            }
            let context = context_fn(
                display,
                config,
                ptr::null_mut(),
                [0x3098, 3, 0x30fb, 3, 0x30fd, 1, 0x3038].as_ptr(),
            );
            if context.is_null() {
                return Err(format!("eglCreateContext 0x{:x}", error()));
            }
            if make(display, surface, surface, context) == 0 {
                return Err(format!("eglMakeCurrent 0x{:x}", error()));
            }
            let gl = Arc::new(glow::Context::from_loader_function(|s| {
                proc_addr(CString::new(s).unwrap().as_ptr())
            }));
            eprintln!(
                "EGL {major}.{minor}: {} / {}",
                gl.get_parameter_string(glow::VERSION),
                gl.get_parameter_string(glow::RENDERER)
            );
            let painter = Painter::new(gl.clone(), "", None, false).map_err(|e| e.to_string())?;
            Ok(Self {
                _egl: egl,
                gl,
                painter,
                display,
                surface,
                context,
                width,
                height,
            })
        }
    }
    pub fn paint(&mut self, ctx: &egui::Context, mut output: egui::FullOutput) {
        let size = [self.width, self.height];
        let primitives =
            ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        self.painter.clear(size, [0.0, 0.0, 0.0, 1.0]);
        self.painter.paint_and_update_textures(
            size,
            output.pixels_per_point,
            &primitives,
            &mut output.textures_delta,
        );
    }
    pub fn png(&self, path: &Path) -> Result<(), String> {
        let mut buffer = vec![0u8; self.width as usize * self.height as usize * 4];
        // SAFETY: current context and correctly sized pixel pack buffer.
        unsafe {
            self.gl.finish();
            self.gl.read_pixels(
                0,
                0,
                self.width as i32,
                self.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut buffer)),
            );
        }
        let img = image::RgbaImage::from_raw(self.width, self.height, buffer)
            .ok_or("pixel buffer dimensions")?;
        image::imageops::flip_vertical(&img)
            .save(path)
            .map_err(|e| e.to_string())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.painter.destroy();
        unsafe {
            let make = self
                ._egl
                .get::<unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> u32>(
                    b"eglMakeCurrent\0",
                )
                .unwrap();
            let destroy_context = self
                ._egl
                .get::<unsafe extern "C" fn(EglDisplay, EglContext) -> u32>(b"eglDestroyContext\0")
                .unwrap();
            let destroy_surface = self
                ._egl
                .get::<unsafe extern "C" fn(EglDisplay, EglSurface) -> u32>(b"eglDestroySurface\0")
                .unwrap();
            let terminate = self
                ._egl
                .get::<unsafe extern "C" fn(EglDisplay) -> u32>(b"eglTerminate\0")
                .unwrap();
            make(
                self.display,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            destroy_context(self.display, self.context);
            destroy_surface(self.display, self.surface);
            terminate(self.display);
        }
    }
}
