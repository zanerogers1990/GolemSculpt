//! Intel Open Image Denoise (Apache 2.0, the denoiser Blender uses), the
//! better of the path tracer's two denoisers (Phase 5 stage 2,
//! docs/renderer-plan.md). Not linked: its libraries are loaded, when they
//! are there, from an `oidn` folder beside the exe, which
//! tools/fetch-oidn.ps1 fills from Intel's own release. Without them, or if
//! they fail, renders use the built-in denoiser (denoise.rs).
//!
//! It runs on the graphics card through CUDA where the card is NVIDIA's,
//! otherwise on the processor, and always on a worker thread: a still
//! render's window never waits for it.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

type Handle = *mut c_void;

/// The functions used, from OpenImageDenoise.dll (oidn.h).
struct Api {
    new_device: unsafe extern "C" fn(i32) -> Handle,
    commit_device: unsafe extern "C" fn(Handle),
    get_device_error: unsafe extern "C" fn(Handle, *mut *const c_char) -> i32,
    get_device_int: unsafe extern "C" fn(Handle, *const c_char) -> i32,
    new_buffer: unsafe extern "C" fn(Handle, usize) -> Handle,
    write_buffer: unsafe extern "C" fn(Handle, usize, usize, *const c_void),
    read_buffer: unsafe extern "C" fn(Handle, usize, usize, *mut c_void),
    release_buffer: unsafe extern "C" fn(Handle),
    new_filter: unsafe extern "C" fn(Handle, *const c_char) -> Handle,
    set_filter_image: unsafe extern "C" fn(Handle, *const c_char, Handle, i32, usize, usize, usize, usize, usize),
    set_filter_bool: unsafe extern "C" fn(Handle, *const c_char, bool),
    set_filter_int: unsafe extern "C" fn(Handle, *const c_char, i32),
    commit_filter: unsafe extern "C" fn(Handle),
    execute_filter: unsafe extern "C" fn(Handle),
    release_filter: unsafe extern "C" fn(Handle),
}

/// The libraries and the device made with them.
struct Oidn {
    api: Api,
    device: Handle,
    /// What it runs on, as oidn.h numbers it (1 the processor, 3 CUDA ...).
    kind: i32,
    /// Kept loaded while the device lives.
    _libraries: Vec<libloading::Library>,
}

// SAFETY: the device is used by one thread at a time, behind `DENOISER`'s
// mutex, as oidn.h allows.
unsafe impl Send for Oidn {}

const OIDN_FORMAT_FLOAT3: i32 = 3;
const OIDN_QUALITY_HIGH: i32 = 6;
const OIDN_DEVICE_TYPE_DEFAULT: i32 = 0;

/// Where the libraries are looked for: an `oidn` folder beside the exe.
pub fn folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut beside = exe.parent()?;
    // A test exe is in the build's `deps` folder, one below the app's.
    if cfg!(test) && beside.ends_with("deps") {
        beside = beside.parent()?;
    }
    Some(beside.join("oidn"))
}

/// Whether the libraries are there (they are not loaded to find out).
pub fn present() -> bool {
    folder().is_some_and(|f| f.join("OpenImageDenoise.dll").is_file() || f.join("libOpenImageDenoise.so.2").is_file())
}

static DENOISER: OnceLock<Result<Mutex<Oidn>, String>> = OnceLock::new();

/// Loads a library from `folder`, finding what it needs beside it.
fn load(folder: &std::path::Path, name: &str) -> Result<libloading::Library, String> {
    let path = folder.join(name);
    #[cfg(windows)]
    // SAFETY: Intel's library, from its own release, run as documented.
    let library = unsafe {
        use libloading::os::windows::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library};
        Library::load_with_flags(&path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
            .map(libloading::Library::from)
    };
    #[cfg(not(windows))]
    // SAFETY: as above.
    let library = unsafe { libloading::Library::new(&path) };
    library.map_err(|e| format!("could not load {}: {e}", path.display()))
}

impl Oidn {
    fn open() -> Result<Oidn, String> {
        let folder = folder().ok_or("no folder for the denoiser")?;
        let mut libraries = Vec::new();
        // What the main library and its devices need, loaded first from the
        // folder so they are found there and not elsewhere on the PC.
        for needed in ["tbb12.dll", "OpenImageDenoise_core.dll"] {
            if folder.join(needed).is_file() {
                libraries.push(load(&folder, needed)?);
            }
        }
        let main = if cfg!(windows) { "OpenImageDenoise.dll" } else { "libOpenImageDenoise.so.2" };
        let library = load(&folder, main)?;
        macro_rules! get {
            ($name:literal) => {
                // SAFETY: the signature is oidn.h's for this name.
                *unsafe { library.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| format!("the denoiser has no {}: {e}", $name))?
            };
        }
        let api = Api {
            new_device: get!("oidnNewDevice"),
            commit_device: get!("oidnCommitDevice"),
            get_device_error: get!("oidnGetDeviceError"),
            get_device_int: get!("oidnGetDeviceInt"),
            new_buffer: get!("oidnNewBuffer"),
            write_buffer: get!("oidnWriteBuffer"),
            read_buffer: get!("oidnReadBuffer"),
            release_buffer: get!("oidnReleaseBuffer"),
            new_filter: get!("oidnNewFilter"),
            set_filter_image: get!("oidnSetFilterImage"),
            set_filter_bool: get!("oidnSetFilterBool"),
            set_filter_int: get!("oidnSetFilterInt"),
            commit_filter: get!("oidnCommitFilter"),
            execute_filter: get!("oidnExecuteFilter"),
            release_filter: get!("oidnReleaseFilter"),
        };
        libraries.push(library);
        // SAFETY: oidn.h's calls in its order: make the device, commit it.
        let device = unsafe { (api.new_device)(OIDN_DEVICE_TYPE_DEFAULT) };
        if device.is_null() {
            return Err("the denoiser found nothing to run on".into());
        }
        let mut oidn = Oidn { api, device, kind: 0, _libraries: libraries };
        // SAFETY: a device just made.
        unsafe { (oidn.api.commit_device)(device) };
        oidn.check()?;
        let name = CString::new("type").unwrap();
        // SAFETY: a committed device, a parameter oidn.h names.
        oidn.kind = unsafe { (oidn.api.get_device_int)(device, name.as_ptr()) };
        Ok(oidn)
    }

    /// The device's last error, if any.
    fn check(&self) -> Result<(), String> {
        let mut message: *const c_char = std::ptr::null();
        // SAFETY: the device is live; the message is the library's, read at once.
        let code = unsafe { (self.api.get_device_error)(self.device, &mut message) };
        if code == 0 {
            return Ok(());
        }
        let text = if message.is_null() {
            String::new()
        } else {
            // SAFETY: a C string the library keeps until the next call.
            unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned()
        };
        Err(format!("the denoiser failed ({code}): {text}"))
    }

    fn run(&self, size: (u32, u32), color: &[f32], albedo: &[f32], normal: &[f32]) -> Result<Vec<f32>, String> {
        let (w, h) = (size.0 as usize, size.1 as usize);
        let bytes = w * h * 3 * 4;
        if [color, albedo, normal].iter().any(|i| i.len() * 4 != bytes) {
            return Err("the denoiser was given pictures of the wrong size".into());
        }
        let api = &self.api;
        let names: Vec<CString> =
            ["color", "albedo", "normal", "output", "hdr", "cleanAux", "quality", "RT"].map(|n| CString::new(n).unwrap()).into();
        let mut out = vec![0.0f32; w * h * 3];
        // SAFETY: oidn.h's calls in its order, on buffers of `bytes` filled
        // from slices of as many, each released before returning.
        unsafe {
            let buffers: Vec<Handle> = (0..4).map(|_| (api.new_buffer)(self.device, bytes)).collect();
            let release = |filter: Handle| {
                if !filter.is_null() {
                    (api.release_filter)(filter);
                }
                for &b in &buffers {
                    if !b.is_null() {
                        (api.release_buffer)(b);
                    }
                }
            };
            if buffers.iter().any(|b| b.is_null()) {
                release(std::ptr::null_mut());
                return Err(self.check().err().unwrap_or_else(|| "the denoiser had no room".into()));
            }
            for (buffer, image) in buffers.iter().zip([color, albedo, normal]) {
                (api.write_buffer)(*buffer, 0, bytes, image.as_ptr().cast());
            }
            let filter = (api.new_filter)(self.device, names[7].as_ptr());
            if filter.is_null() {
                release(filter);
                return Err(self.check().err().unwrap_or_else(|| "the denoiser has no RT filter".into()));
            }
            for (i, buffer) in buffers.iter().enumerate() {
                (api.set_filter_image)(filter, names[i].as_ptr(), *buffer, OIDN_FORMAT_FLOAT3, w, h, 0, 0, 0);
            }
            // Light as it is, brighter than white where it is; the colour and
            // normal are free of noise (what the camera's ray met first,
            // averaged), so the filter may trust them for every edge.
            (api.set_filter_bool)(filter, names[4].as_ptr(), true);
            (api.set_filter_bool)(filter, names[5].as_ptr(), true);
            (api.set_filter_int)(filter, names[6].as_ptr(), OIDN_QUALITY_HIGH);
            (api.commit_filter)(filter);
            (api.execute_filter)(filter);
            let done = self.check();
            if done.is_ok() {
                (api.read_buffer)(buffers[3], 0, bytes, out.as_mut_ptr().cast());
            }
            release(filter);
            done?;
        }
        Ok(out)
    }
}

/// Denoises a picture of `size`: its light, its surfaces' colour and their
/// normals, three floats a pixel each. Loads the libraries the first time.
/// Gives back the denoised light and what it ran on, or why it could not.
pub fn denoise(size: (u32, u32), color: &[f32], albedo: &[f32], normal: &[f32]) -> Result<(Vec<f32>, &'static str), String> {
    let denoiser = DENOISER.get_or_init(|| Oidn::open().map(Mutex::new));
    let oidn = denoiser.as_ref().map_err(Clone::clone)?.lock().map_err(|_| "the denoiser stopped".to_string())?;
    let on = match oidn.kind {
        1 => "the processor",
        3 => "the graphics card (CUDA)",
        4 => "the graphics card (HIP)",
        2 => "the graphics card (SYCL)",
        _ => "the graphics card",
    };
    Ok((oidn.run(size, color, albedo, normal)?, on))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Denoises a small noisy picture with the libraries in the test exe's
    /// `oidn` folder, when they are there: a flat grey with noise comes
    /// back flatter and as bright. Run by name:
    /// `cargo test --release oidn -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_noisy_grey_comes_back_flat() {
        if !present() {
            println!("no denoiser in {:?}", folder());
            return;
        }
        let size = (64, 64);
        let n = 64 * 64;
        let mut seed = 1u32;
        let color: Vec<f32> = (0..n * 3)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                0.5 + ((seed >> 8) as f32 / 16777216.0 - 0.5) * 0.4
            })
            .collect();
        let albedo = vec![0.8f32; n * 3];
        let normal: Vec<f32> = (0..n).flat_map(|_| [0.0f32, 0.0, 1.0]).collect();
        let (out, on) = denoise(size, &color, &albedo, &normal).expect("denoised");
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let spread = |v: &[f32]| {
            let m = mean(v);
            (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32).sqrt()
        };
        println!("on {on}: mean {} -> {}, spread {} -> {}", mean(&color), mean(&out), spread(&color), spread(&out));
        assert!((mean(&out) - mean(&color)).abs() < 0.02);
        assert!(spread(&out) < spread(&color) * 0.5);
    }
}
