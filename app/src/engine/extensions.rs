//! Installing extensions from the Chrome Web Store without asking, which only the patched CEF
//! does (amenophis/cef-builds, `silent-webstore-install.patch`).

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;

/// The patched CEF's install from the Chrome Web Store without asking (amenophis/cef-builds,
/// `silent-webstore-install.patch`): of the profile whose web data is in `cache_path`, the
/// extension `extension_id`; `done` then runs once on the UI thread with `context` and 0 for
/// success. It returns 0 if it cannot start.
type SilentInstall = unsafe extern "C" fn(
    cache_path: *const c_char,
    extension_id: *const c_char,
    done: extern "C" fn(context: *mut c_void, result: c_int),
    context: *mut c_void,
) -> c_int;

/// The patched CEF's silent install, if the app runs on it: the official CEF has none.
fn silent_install() -> Option<SilentInstall> {
    static FOUND: std::sync::OnceLock<Option<SilentInstall>> = std::sync::OnceLock::new();
    *FOUND.get_or_init(find_silent_install)
}

#[cfg(target_os = "macos")]
fn find_silent_install() -> Option<SilentInstall> {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 0x1;
    const RTLD_NOLOAD: c_int = 0x10;
    // The framework main loaded, by the same path (cef::library_loader).
    let exe = std::env::current_exe().ok()?;
    let framework = exe
        .parent()?
        .join("../Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework")
        .canonicalize()
        .ok()?;
    let path = CString::new(framework.as_os_str().as_bytes()).ok()?;
    // SAFETY: NOLOAD only finds the framework already loaded, which stays loaded until the app ends.
    let framework = unsafe { dlopen(path.as_ptr(), RTLD_LAZY | RTLD_NOLOAD) };
    if framework.is_null() {
        return None;
    }
    // SAFETY: a symbol of a loaded image, looked up by a NUL-terminated name.
    let symbol = unsafe { dlsym(framework, c"arbalete_install_webstore_extension".as_ptr()) };
    // SAFETY: the patch exports it with this signature.
    (!symbol.is_null())
        .then(|| unsafe { std::mem::transmute::<*mut c_void, SilentInstall>(symbol) })
}

#[cfg(not(target_os = "macos"))]
fn find_silent_install() -> Option<SilentInstall> {
    None
}

/// Whether the engine installs extensions from the Web Store without asking.
pub fn installs_silently() -> bool {
    silent_install().is_some()
}

/// Installs the extension `id` from the Web Store without asking, in the profile whose web data
/// is in `dir`: `done` then runs once on the UI thread with Chromium's result, 0 for success.
/// False if it cannot start.
pub fn install_silently(dir: &Path, id: &str, done: fn(i32)) -> bool {
    let Some(install) = silent_install() else {
        return false;
    };
    let (Some(dir), Ok(id)) = (
        dir.to_str().and_then(|dir| CString::new(dir).ok()),
        CString::new(id),
    ) else {
        return false;
    };
    // SAFETY: NUL-terminated strings that outlive the call, which copies them; the context is
    // `done`, which `installed` gives back.
    unsafe { install(dir.as_ptr(), id.as_ptr(), installed, done as *mut c_void) == 1 }
}

extern "C" fn installed(context: *mut c_void, result: c_int) {
    // SAFETY: the context install_silently gave, a `fn(i32)`.
    let done = unsafe { std::mem::transmute::<*mut c_void, fn(i32)>(context) };
    done(result);
}
