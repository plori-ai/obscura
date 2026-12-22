use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::NonNull;
use std::sync::OnceLock;

use deno_core::{op2, v8, OpState};
use libloading::Library;
use obscura_dom::NodeId;

use crate::ops::{frame_canvas_paint_damage, SharedState};

type Open = unsafe extern "C" fn() -> *mut c_void;
type Close = unsafe extern "C" fn(*mut c_void);
type Call = unsafe extern "C" fn(
    *mut c_void, *const c_char, *const f64, usize, *mut u8, usize,
) -> *const c_char;

struct Driver {
    open: Open,
    close: Close,
    call: Call,
    _library: Library,
}

#[cfg(target_os = "linux")]
fn software_driver(directory: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::symlink;
    let Some(work) = std::env::var_os("OBSCURA_VIDEO_WORK_DIR") else {
        return Ok(directory.join("libwebgl.so"));
    };
    let job = std::path::PathBuf::from(work).join("webgl");
    std::fs::create_dir(&job)?;
    for file in ["libwebgl.so", "libEGL.so", "libGLESv2.so", "libvk_swiftshader.so", "vk_swiftshader_icd.json"] {
        symlink(directory.join(file), job.join(file))?;
    }
    let threads = std::env::var("OBSCURA_WEBGL_THREADS").ok()
        .and_then(|s| s.parse::<std::num::NonZeroUsize>().ok())
        .or_else(|| std::thread::available_parallelism().ok())
        .map_or(1, |n| n.get());
    let mut config = format!("[Processor]\nThreadCount={threads}\n");
    if let Ok(status) = std::fs::read_to_string("/proc/thread-self/status") {
        if let Some(mask) = status.lines().find_map(|line| line.strip_prefix("Cpus_allowed:")) {
            if let Ok(bits) = u64::from_str_radix(&mask.trim().replace(',', ""), 16) {
                config.push_str(&format!("AffinityMask={bits}\n"));
            }
        }
    }
    std::fs::write(job.join("SwiftShader.ini"), config)?;
    Ok(job.join("libwebgl.so"))
}

impl Driver {
    fn load() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let directory = exe.parent()?.join("webgl");
        let path = directory.join("libwebgl.so");
        #[cfg(target_os = "linux")]
        let path = if std::env::var_os("VK_DRIVER_FILES").is_none() && std::env::var_os("VK_ICD_FILENAMES").is_none() {
            software_driver(&directory).ok()?
        } else {
            path
        };
        unsafe {
            let library = Library::new(path).ok()?;
            Some(Self {
                open: *library.get(b"webgl_open\0").ok()?,
                close: *library.get(b"webgl_close\0").ok()?,
                call: *library.get(b"webgl_call\0").ok()?,
                _library: library,
            })
        }
    }
}

struct Context {
    driver: &'static Driver,
    raw: NonNull<c_void>,
}

impl Context {
    fn new() -> Option<Self> {
        static DRIVER: OnceLock<Option<Driver>> = OnceLock::new();
        let driver = DRIVER.get_or_init(Driver::load).as_ref()?;
        let raw = NonNull::new(unsafe { (driver.open)() })?;
        Some(Self { driver, raw })
    }

    fn call(&mut self, name: &CStr, args: &[f64], bytes: &mut [u8]) -> Option<&str> {
        unsafe {
            let result = (self.driver.call)(
                self.raw.as_ptr(), name.as_ptr(), args.as_ptr(), args.len(),
                bytes.as_mut_ptr(), bytes.len(),
            );
            if result.is_null() { return None; }
            // The adapter owns the result until the next call on this context.
            CStr::from_ptr(result).to_str().ok()
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe { (self.driver.close)(self.raw.as_ptr()); }
    }
}

#[derive(Default)]
pub(crate) struct VideoContexts(HashMap<u32, Context>);

#[op2]
pub(crate) fn op_video_webgl_factory<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>, state: &OpState,
) -> Option<v8::Local<'s, v8::Function>> {
    if !state.has::<VideoContexts>() { return None; }
    let exe = std::env::current_exe().ok()?;
    let source = std::fs::read_to_string(exe.parent()?.join("webgl/webgl.js")).ok()?;
    let source = v8::String::new(scope, &source)?;
    let script = v8::Script::compile(scope, source, None)?;
    script.run(scope)?.try_into().ok()
}

#[op2]
#[string]
pub(crate) fn op_video_webgl(
    state: &mut OpState, nid: u32, #[string] name: &str,
    #[buffer] args: &[f64], #[buffer] bytes: &mut [u8],
) -> Option<String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let contexts = &mut state.try_borrow_mut::<VideoContexts>()?.0;
        if name == "release" {
            contexts.remove(&nid);
            let shared = state.borrow::<SharedState>().clone();
            frame_canvas_paint_damage(state, nid, 0);
            shared.borrow_mut().canvas_surfaces.remove(&NodeId::new(nid));
            return Some(String::new());
        }
        if name == "create" {
            let mut context = Context::new()?;
            if context.call(c"create", args, bytes)? != "true" { return None; }
            contexts.insert(nid, context);
            return Some("true".to_owned());
        }
        let name = CString::new(name).ok()?;
        contexts.get_mut(&nid)?.call(&name, args, bytes).map(str::to_owned)
    })).ok().flatten()
}

pub(crate) fn present(state: &mut OpState) -> Result<(), String> {
    if !state.has::<VideoContexts>() { return Ok(()); }
    let shared = state.borrow::<SharedState>().clone();
    let mut damaged = Vec::new();
    for (&nid, context) in &mut state.borrow_mut::<VideoContexts>().0 {
        let mut page = shared.borrow_mut();
        let Some(surface) = page.canvas_surfaces.get_mut(&NodeId::new(nid)) else { continue };
        match context.call(c"present", &[], &mut surface.pixels) {
            Some("true") => damaged.push(nid),
            Some("false") => {}
            _ => return Err("WebGL drawing buffer readback failed".into()),
        }
    }
    for nid in damaged { frame_canvas_paint_damage(state, nid, 0); }
    Ok(())
}
