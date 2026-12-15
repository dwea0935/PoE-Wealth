use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Result of an explicit, user-confirmed interactive screen-region capture.
#[derive(Debug, Clone)]
pub struct CapturedScreenshot {
    pub bytes: Vec<u8>,
    pub saved_path: Option<PathBuf>,
    pub source_label: String,
}

/// Returns the user's standard Screenshots folder (`~/Pictures/Screenshots` on Linux,
/// `%USERPROFILE%\Pictures\Screenshots` on Windows).
pub fn default_screenshots_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        let pictures = std::process::Command::new("xdg-user-dir")
            .arg("PICTURES")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join("Pictures")
            });
        pictures.join("Screenshots")
    }

    #[cfg(target_os = "windows")]
    {
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| {
                let d = std::env::var_os("HOMEDRIVE")?;
                let p = std::env::var_os("HOMEPATH")?;
                let mut full = PathBuf::from(d);
                full.push(p);
                Some(full)
            })
            .unwrap_or_else(std::env::temp_dir);
        home.join("Pictures").join("Screenshots")
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        std::env::temp_dir().join("Screenshots")
    }
}

/// Decodes a `file://` URI returned by `xdg-desktop-portal` into a local `PathBuf`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn percent_decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri
        .trim()
        .strip_prefix("file://localhost")
        .or_else(|| uri.trim().strip_prefix("file://"))?;
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            if let Ok(val) = u8::from_str_radix(hex, 16) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

/// Saves captured PNG bytes into `dir` under a collision-free timestamped filename.
pub(crate) fn save_screenshot_bytes_to_dir(dir: &Path, bytes: &[u8]) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("Could not create screenshots directory {}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    for suffix in 0..100u32 {
        let name = if suffix == 0 {
            format!("poe-wealth-{stamp}.png")
        } else {
            format!("poe-wealth-{stamp}-{suffix}.png")
        };
        let path = dir.join(&name);
        if !path.exists() {
            std::fs::write(&path, bytes)
                .with_context(|| format!("Could not save screenshot to {}", path.display()))?;
            return Ok(path);
        }
    }
    anyhow::bail!("Could not allocate a unique filename in {}", dir.display())
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn finalize_captured_bytes(bytes: Vec<u8>, existing_path: Option<PathBuf>) -> Result<CapturedScreenshot> {
    if bytes.len() <= 64 {
        anyhow::bail!("Captured screenshot image was empty.");
    }
    let screenshots_dir = default_screenshots_dir();
    let already_in_screenshots = existing_path
        .as_ref()
        .is_some_and(|p| p.starts_with(&screenshots_dir));
    let saved_path = if already_in_screenshots {
        existing_path
    } else {
        save_screenshot_bytes_to_dir(&screenshots_dir, &bytes).ok()
    };
    let source_label = saved_path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Captured screen area".to_string());
    Ok(CapturedScreenshot {
        bytes,
        saved_path,
        source_label,
    })
}

/// Launches the desktop's interactive area-selection screenshot capture, saves the PNG into the
/// user's standard Screenshots folder, and returns the image bytes for local offline parsing.
///
/// Returns `Ok(None)` when the user cancels the selection.
pub fn capture_screen_area_screenshot(
    lang: poe_core::i18n::AppLanguage,
) -> Result<Option<CapturedScreenshot>> {
    #[cfg(target_os = "linux")]
    {
        let _ = lang;
        linux_capture::capture_screen_area_linux()
    }

    #[cfg(target_os = "windows")]
    {
        windows_capture::capture_screen_area_windows(lang)
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = lang;
        anyhow::bail!("Interactive screen-area capture is not supported on this OS.")
    }
}

/// Pre-darkens a 32-bit BGRA desktop capture buffer once before displaying the capture overlay,
/// so every `WM_PAINT` frame is a sub-millisecond hardware `BitBlt` with zero per-frame blending.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn darken_bgra_pixels(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0.iter_mut()) {
        d[0] = ((u32::from(s[0]) * 120) >> 8) as u8;
        d[1] = ((u32::from(s[1]) * 114) >> 8) as u8;
        d[2] = ((u32::from(s[2]) * 110) >> 8) as u8;
        d[3] = 255;
    }
}

/// Crops a `(x, y, w, h)` rectangle from a top-down 32-bit BGRA monitor buffer, converts to
/// opaque RGBA, and encodes a lossless PNG in memory.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn crop_bgra_to_png(
    bgra: &[u8],
    img_w: u32,
    img_h: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Result<Vec<u8>> {
    use image::{ColorType, ImageEncoder};
    if w == 0 || h == 0 || x.saturating_add(w) > img_w || y.saturating_add(h) > img_h {
        anyhow::bail!("Capture selection rectangle ({x},{y} {w}x{h}) exceeds monitor bounds ({img_w}x{img_h}).");
    }
    let expected_len = (img_w as usize)
        .checked_mul(img_h as usize)
        .and_then(|px| px.checked_mul(4))
        .context("Monitor buffer dimensions overflowed")?;
    if bgra.len() < expected_len {
        anyhow::bail!("Monitor BGRA buffer smaller than expected dimensions.");
    }
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    let src_stride = (img_w as usize) * 4;
    let dst_stride = (w as usize) * 4;
    for row in 0..(h as usize) {
        let s_off = (y as usize + row) * src_stride + (x as usize) * 4;
        let d_off = row * dst_stride;
        let src_row = &bgra[s_off..s_off + dst_stride];
        let dst_row = &mut rgba[d_off..d_off + dst_stride];
        for (s, d) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
    }
    let mut png_bytes = Vec::with_capacity((w as usize) * (h as usize));
    let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(&rgba, w, h, ColorType::Rgba8.into())
        .context("Failed encoding captured screen area to PNG")?;
    Ok(png_bytes)
}

#[cfg(any(target_os = "windows", test))]
pub(crate) type RectI32 = (i32, i32, i32, i32);

#[cfg(any(target_os = "windows", test))]
pub(crate) struct ActionBarLayout {
    pub bar: RectI32,
    pub confirm: RectI32,
    pub cancel: RectI32,
}

/// Computes the panel and Confirm/Cancel button rects (in monitor-local coordinates) for the
/// floating confirmation bar beneath (or above) a completed selection rectangle.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn compute_action_bar_layout(
    sel: RectI32,
    mon_w: i32,
    mon_h: i32,
    confirm_w: i32,
    cancel_w: i32,
    bar_h: i32,
) -> ActionBarLayout {
    let (_sx0, sy0, sx1, sy1) = sel;
    let pad = 6;
    let gap = 6;
    let btn_h = (bar_h - pad * 2).max(20);
    let bar_w = pad + confirm_w + gap + cancel_w + pad;
    let bx = (sx1 - bar_w).min(mon_w - bar_w - 8).max(8);
    let by = if sy1 + 8 + bar_h + 8 <= mon_h {
        sy1 + 8
    } else if sy0 - 8 - bar_h >= 8 {
        sy0 - 8 - bar_h
    } else {
        (mon_h - bar_h - 8).max(8)
    };
    let bar = (bx, by, bx + bar_w, by + bar_h);
    let confirm = (bx + pad, by + pad, bx + pad + confirm_w, by + pad + btn_h);
    let cancel = (
        confirm.2 + gap,
        by + pad,
        confirm.2 + gap + cancel_w,
        by + pad + btn_h,
    );
    ActionBarLayout {
        bar,
        confirm,
        cancel,
    }
}

#[cfg(target_os = "linux")]
mod linux_capture {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int, c_uint, c_void};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    enum PortalOutcome {
        Captured(PathBuf),
        Cancelled,
        Unavailable(String),
    }

    #[repr(C)]
    struct DBusError {
        name: *const c_char,
        message: *const c_char,
        flags: u32,
        _pad: u32,
        padding1: *mut c_void,
    }

    impl DBusError {
        fn zeroed() -> Self {
            Self {
                name: std::ptr::null(),
                message: std::ptr::null(),
                flags: 0,
                _pad: 0,
                padding1: std::ptr::null_mut(),
            }
        }

        fn is_set(&self) -> bool {
            !self.name.is_null()
        }

        unsafe fn describe(&self) -> String {
            let msg = if !self.message.is_null() {
                CStr::from_ptr(self.message).to_string_lossy().into_owned()
            } else if !self.name.is_null() {
                CStr::from_ptr(self.name).to_string_lossy().into_owned()
            } else {
                "unknown D-Bus error".to_string()
            };
            msg
        }
    }

    #[repr(C)]
    struct DBusMessageIter {
        _opaque: [usize; 16],
    }

    impl DBusMessageIter {
        fn zeroed() -> Self {
            Self { _opaque: [0; 16] }
        }
    }

    const DBUS_BUS_SESSION: c_int = 0;
    const DBUS_TYPE_INVALID: c_int = 0;
    const DBUS_TYPE_BOOLEAN: c_int = b'b' as c_int;
    const DBUS_TYPE_UINT32: c_int = b'u' as c_int;
    const DBUS_TYPE_STRING: c_int = b's' as c_int;
    const DBUS_TYPE_OBJECT_PATH: c_int = b'o' as c_int;
    const DBUS_TYPE_ARRAY: c_int = b'a' as c_int;
    const DBUS_TYPE_VARIANT: c_int = b'v' as c_int;
    const DBUS_TYPE_DICT_ENTRY: c_int = b'e' as c_int;

    struct LibDbus {
        handle: *mut c_void,
        error_init: unsafe extern "C" fn(*mut DBusError),
        error_free: unsafe extern "C" fn(*mut DBusError),
        bus_get_private: unsafe extern "C" fn(c_int, *mut DBusError) -> *mut c_void,
        bus_get_unique_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
        bus_add_match: unsafe extern "C" fn(*mut c_void, *const c_char, *mut DBusError),
        connection_set_exit_on_disconnect: unsafe extern "C" fn(*mut c_void, c_uint),
        connection_send_with_reply_and_block:
            unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, *mut DBusError) -> *mut c_void,
        connection_read_write: unsafe extern "C" fn(*mut c_void, c_int) -> c_uint,
        connection_pop_message: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        connection_close: unsafe extern "C" fn(*mut c_void),
        connection_unref: unsafe extern "C" fn(*mut c_void),
        message_new_method_call: unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
        ) -> *mut c_void,
        message_iter_init_append: unsafe extern "C" fn(*mut c_void, *mut DBusMessageIter),
        message_iter_append_basic:
            unsafe extern "C" fn(*mut DBusMessageIter, c_int, *const c_void) -> c_uint,
        message_iter_open_container: unsafe extern "C" fn(
            *mut DBusMessageIter,
            c_int,
            *const c_char,
            *mut DBusMessageIter,
        ) -> c_uint,
        message_iter_close_container:
            unsafe extern "C" fn(*mut DBusMessageIter, *mut DBusMessageIter) -> c_uint,
        message_iter_init: unsafe extern "C" fn(*mut c_void, *mut DBusMessageIter) -> c_uint,
        message_iter_get_arg_type: unsafe extern "C" fn(*mut DBusMessageIter) -> c_int,
        message_iter_get_basic: unsafe extern "C" fn(*mut DBusMessageIter, *mut c_void),
        message_iter_recurse: unsafe extern "C" fn(*mut DBusMessageIter, *mut DBusMessageIter),
        message_iter_next: unsafe extern "C" fn(*mut DBusMessageIter) -> c_uint,
        message_is_signal:
            unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_uint,
        message_get_path: unsafe extern "C" fn(*mut c_void) -> *const c_char,
        message_unref: unsafe extern "C" fn(*mut c_void),
    }

    impl Drop for LibDbus {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    libc::dlclose(self.handle);
                }
            }
        }
    }

    impl LibDbus {
        unsafe fn load() -> Option<Self> {
            let mut handle = std::ptr::null_mut();
            for lib in [c"libdbus-1.so.3", c"libdbus-1.so"] {
                handle = libc::dlopen(lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                if !handle.is_null() {
                    break;
                }
            }
            if handle.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let ptr = libc::dlsym(handle, concat!($name, "\0").as_ptr() as *const c_char);
                    if ptr.is_null() {
                        libc::dlclose(handle);
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(ptr)
                }};
            }
            Some(Self {
                handle,
                error_init: sym!("dbus_error_init", unsafe extern "C" fn(*mut DBusError)),
                error_free: sym!("dbus_error_free", unsafe extern "C" fn(*mut DBusError)),
                bus_get_private: sym!(
                    "dbus_bus_get_private",
                    unsafe extern "C" fn(c_int, *mut DBusError) -> *mut c_void
                ),
                bus_get_unique_name: sym!(
                    "dbus_bus_get_unique_name",
                    unsafe extern "C" fn(*mut c_void) -> *const c_char
                ),
                bus_add_match: sym!(
                    "dbus_bus_add_match",
                    unsafe extern "C" fn(*mut c_void, *const c_char, *mut DBusError)
                ),
                connection_set_exit_on_disconnect: sym!(
                    "dbus_connection_set_exit_on_disconnect",
                    unsafe extern "C" fn(*mut c_void, c_uint)
                ),
                connection_send_with_reply_and_block: sym!(
                    "dbus_connection_send_with_reply_and_block",
                    unsafe extern "C" fn(
                        *mut c_void,
                        *mut c_void,
                        c_int,
                        *mut DBusError
                    ) -> *mut c_void
                ),
                connection_read_write: sym!(
                    "dbus_connection_read_write",
                    unsafe extern "C" fn(*mut c_void, c_int) -> c_uint
                ),
                connection_pop_message: sym!(
                    "dbus_connection_pop_message",
                    unsafe extern "C" fn(*mut c_void) -> *mut c_void
                ),
                connection_close: sym!(
                    "dbus_connection_close",
                    unsafe extern "C" fn(*mut c_void)
                ),
                connection_unref: sym!(
                    "dbus_connection_unref",
                    unsafe extern "C" fn(*mut c_void)
                ),
                message_new_method_call: sym!(
                    "dbus_message_new_method_call",
                    unsafe extern "C" fn(
                        *const c_char,
                        *const c_char,
                        *const c_char,
                        *const c_char
                    ) -> *mut c_void
                ),
                message_iter_init_append: sym!(
                    "dbus_message_iter_init_append",
                    unsafe extern "C" fn(*mut c_void, *mut DBusMessageIter)
                ),
                message_iter_append_basic: sym!(
                    "dbus_message_iter_append_basic",
                    unsafe extern "C" fn(*mut DBusMessageIter, c_int, *const c_void) -> c_uint
                ),
                message_iter_open_container: sym!(
                    "dbus_message_iter_open_container",
                    unsafe extern "C" fn(
                        *mut DBusMessageIter,
                        c_int,
                        *const c_char,
                        *mut DBusMessageIter
                    ) -> c_uint
                ),
                message_iter_close_container: sym!(
                    "dbus_message_iter_close_container",
                    unsafe extern "C" fn(*mut DBusMessageIter, *mut DBusMessageIter) -> c_uint
                ),
                message_iter_init: sym!(
                    "dbus_message_iter_init",
                    unsafe extern "C" fn(*mut c_void, *mut DBusMessageIter) -> c_uint
                ),
                message_iter_get_arg_type: sym!(
                    "dbus_message_iter_get_arg_type",
                    unsafe extern "C" fn(*mut DBusMessageIter) -> c_int
                ),
                message_iter_get_basic: sym!(
                    "dbus_message_iter_get_basic",
                    unsafe extern "C" fn(*mut DBusMessageIter, *mut c_void)
                ),
                message_iter_recurse: sym!(
                    "dbus_message_iter_recurse",
                    unsafe extern "C" fn(*mut DBusMessageIter, *mut DBusMessageIter)
                ),
                message_iter_next: sym!(
                    "dbus_message_iter_next",
                    unsafe extern "C" fn(*mut DBusMessageIter) -> c_uint
                ),
                message_is_signal: sym!(
                    "dbus_message_is_signal",
                    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_uint
                ),
                message_get_path: sym!(
                    "dbus_message_get_path",
                    unsafe extern "C" fn(*mut c_void) -> *const c_char
                ),
                message_unref: sym!("dbus_message_unref", unsafe extern "C" fn(*mut c_void)),
            })
        }
    }

    unsafe fn append_dict_string(
        dbus: &LibDbus,
        dict: &mut DBusMessageIter,
        key: &CStr,
        val: &CStr,
    ) -> bool {
        let mut entry = DBusMessageIter::zeroed();
        let mut variant = DBusMessageIter::zeroed();
        if (dbus.message_iter_open_container)(dict, DBUS_TYPE_DICT_ENTRY, std::ptr::null(), &mut entry) == 0 {
            return false;
        }
        let k_ptr = key.as_ptr();
        let v_ptr = val.as_ptr();
        let ok = (dbus.message_iter_append_basic)(
            &mut entry,
            DBUS_TYPE_STRING,
            (&k_ptr as *const *const c_char).cast(),
        ) != 0
            && (dbus.message_iter_open_container)(&mut entry, DBUS_TYPE_VARIANT, c"s".as_ptr(), &mut variant) != 0
            && (dbus.message_iter_append_basic)(
                &mut variant,
                DBUS_TYPE_STRING,
                (&v_ptr as *const *const c_char).cast(),
            ) != 0
            && (dbus.message_iter_close_container)(&mut entry, &mut variant) != 0;
        let closed = (dbus.message_iter_close_container)(dict, &mut entry) != 0;
        ok && closed
    }

    unsafe fn append_dict_bool(
        dbus: &LibDbus,
        dict: &mut DBusMessageIter,
        key: &CStr,
        val: bool,
    ) -> bool {
        let mut entry = DBusMessageIter::zeroed();
        let mut variant = DBusMessageIter::zeroed();
        if (dbus.message_iter_open_container)(dict, DBUS_TYPE_DICT_ENTRY, std::ptr::null(), &mut entry) == 0 {
            return false;
        }
        let k_ptr = key.as_ptr();
        let b_val: u32 = u32::from(val);
        let ok = (dbus.message_iter_append_basic)(
            &mut entry,
            DBUS_TYPE_STRING,
            (&k_ptr as *const *const c_char).cast(),
        ) != 0
            && (dbus.message_iter_open_container)(&mut entry, DBUS_TYPE_VARIANT, c"b".as_ptr(), &mut variant) != 0
            && (dbus.message_iter_append_basic)(
                &mut variant,
                DBUS_TYPE_BOOLEAN,
                (&b_val as *const u32).cast(),
            ) != 0
            && (dbus.message_iter_close_container)(&mut entry, &mut variant) != 0;
        let closed = (dbus.message_iter_close_container)(dict, &mut entry) != 0;
        ok && closed
    }

    unsafe fn parse_portal_response(dbus: &LibDbus, msg: *mut c_void) -> Option<PortalOutcome> {
        let mut iter = DBusMessageIter::zeroed();
        if (dbus.message_iter_init)(msg, &mut iter) == 0 {
            return None;
        }
        if (dbus.message_iter_get_arg_type)(&mut iter) != DBUS_TYPE_UINT32 {
            return None;
        }
        let mut response_code: u32 = 2;
        (dbus.message_iter_get_basic)(&mut iter, (&mut response_code as *mut u32).cast());
        if response_code != 0 {
            return Some(PortalOutcome::Cancelled);
        }
        if (dbus.message_iter_next)(&mut iter) == 0
            || (dbus.message_iter_get_arg_type)(&mut iter) != DBUS_TYPE_ARRAY
        {
            return Some(PortalOutcome::Unavailable(
                "Screenshot portal returned an unexpected response payload.".to_string(),
            ));
        }

        let mut dict = DBusMessageIter::zeroed();
        (dbus.message_iter_recurse)(&mut iter, &mut dict);
        while (dbus.message_iter_get_arg_type)(&mut dict) == DBUS_TYPE_DICT_ENTRY {
            let mut entry = DBusMessageIter::zeroed();
            (dbus.message_iter_recurse)(&mut dict, &mut entry);
            if (dbus.message_iter_get_arg_type)(&mut entry) == DBUS_TYPE_STRING {
                let mut key_ptr: *const c_char = std::ptr::null();
                (dbus.message_iter_get_basic)(&mut entry, (&mut key_ptr as *mut *const c_char).cast());
                if !key_ptr.is_null()
                    && CStr::from_ptr(key_ptr).to_str().ok() == Some("uri")
                    && (dbus.message_iter_next)(&mut entry) != 0
                    && (dbus.message_iter_get_arg_type)(&mut entry) == DBUS_TYPE_VARIANT
                {
                    let mut var = DBusMessageIter::zeroed();
                    (dbus.message_iter_recurse)(&mut entry, &mut var);
                    if (dbus.message_iter_get_arg_type)(&mut var) == DBUS_TYPE_STRING {
                        let mut uri_ptr: *const c_char = std::ptr::null();
                        (dbus.message_iter_get_basic)(
                            &mut var,
                            (&mut uri_ptr as *mut *const c_char).cast(),
                        );
                        if !uri_ptr.is_null() {
                            let uri_str = CStr::from_ptr(uri_ptr).to_string_lossy();
                            if let Some(path) = percent_decode_file_uri(&uri_str) {
                                return Some(PortalOutcome::Captured(path));
                            }
                        }
                    }
                }
            }
            if (dbus.message_iter_next)(&mut dict) == 0
                || (dbus.message_iter_get_arg_type)(&mut dict) == DBUS_TYPE_INVALID
            {
                break;
            }
        }
        Some(PortalOutcome::Unavailable(
            "Screenshot portal did not return a local file URI.".to_string(),
        ))
    }

    fn capture_via_xdg_portal() -> PortalOutcome {
        static PORTAL_SEQ: AtomicU64 = AtomicU64::new(1);
        unsafe {
            let Some(dbus) = LibDbus::load() else {
                return PortalOutcome::Unavailable("libdbus-1.so.3 not found".to_string());
            };

            let mut err = DBusError::zeroed();
            (dbus.error_init)(&mut err);
            let conn = (dbus.bus_get_private)(DBUS_BUS_SESSION, &mut err);
            if conn.is_null() {
                let msg = err.describe();
                (dbus.error_free)(&mut err);
                return PortalOutcome::Unavailable(msg);
            }
            (dbus.connection_set_exit_on_disconnect)(conn, 0);

            struct ConnGuard<'a>(&'a LibDbus, *mut c_void);
            impl Drop for ConnGuard<'_> {
                fn drop(&mut self) {
                    unsafe {
                        (self.0.connection_close)(self.1);
                        (self.0.connection_unref)(self.1);
                    }
                }
            }
            let _conn_guard = ConnGuard(&dbus, conn);

            let unique_ptr = (dbus.bus_get_unique_name)(conn);
            if unique_ptr.is_null() {
                return PortalOutcome::Unavailable("D-Bus session had no unique name".to_string());
            }
            let unique_clean = CStr::from_ptr(unique_ptr)
                .to_string_lossy()
                .trim_start_matches(':')
                .replace('.', "_");
            let token = format!(
                "poe_wealth_{}_{}",
                std::process::id(),
                PORTAL_SEQ.fetch_add(1, Ordering::Relaxed)
            );
            let expected_path =
                format!("/org/freedesktop/portal/desktop/request/{unique_clean}/{token}");

            if let Ok(rule) = CString::new(format!(
                "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{expected_path}'"
            )) {
                (dbus.error_init)(&mut err);
                (dbus.bus_add_match)(conn, rule.as_ptr(), &mut err);
                if err.is_set() {
                    (dbus.error_free)(&mut err);
                }
            }

            let call = (dbus.message_new_method_call)(
                c"org.freedesktop.portal.Desktop".as_ptr(),
                c"/org/freedesktop/portal/desktop".as_ptr(),
                c"org.freedesktop.portal.Screenshot".as_ptr(),
                c"Screenshot".as_ptr(),
            );
            if call.is_null() {
                return PortalOutcome::Unavailable(
                    "Failed allocating D-Bus Screenshot request".to_string(),
                );
            }

            let mut iter = DBusMessageIter::zeroed();
            (dbus.message_iter_init_append)(call, &mut iter);
            let empty_parent = c"".as_ptr();
            let mut dict = DBusMessageIter::zeroed();
            let token_c = CString::new(token).unwrap_or_else(|_| CString::new("poe_wealth").unwrap());
            let built_ok = (dbus.message_iter_append_basic)(
                &mut iter,
                DBUS_TYPE_STRING,
                (&empty_parent as *const *const c_char).cast(),
            ) != 0
                && (dbus.message_iter_open_container)(
                    &mut iter,
                    DBUS_TYPE_ARRAY,
                    c"{sv}".as_ptr(),
                    &mut dict,
                ) != 0
                && append_dict_string(&dbus, &mut dict, c"handle_token", &token_c)
                && append_dict_bool(&dbus, &mut dict, c"interactive", true)
                && append_dict_bool(&dbus, &mut dict, c"modal", false)
                && (dbus.message_iter_close_container)(&mut iter, &mut dict) != 0;

            if !built_ok {
                (dbus.message_unref)(call);
                return PortalOutcome::Unavailable("Failed encoding Screenshot portal args".to_string());
            }

            (dbus.error_init)(&mut err);
            let reply = (dbus.connection_send_with_reply_and_block)(conn, call, 5_000, &mut err);
            (dbus.message_unref)(call);
            if reply.is_null() {
                let msg = err.describe();
                (dbus.error_free)(&mut err);
                return PortalOutcome::Unavailable(msg);
            }

            let mut request_path = expected_path.clone();
            let mut r_iter = DBusMessageIter::zeroed();
            if (dbus.message_iter_init)(reply, &mut r_iter) != 0
                && (dbus.message_iter_get_arg_type)(&mut r_iter) == DBUS_TYPE_OBJECT_PATH
            {
                let mut path_ptr: *const c_char = std::ptr::null();
                (dbus.message_iter_get_basic)(
                    &mut r_iter,
                    (&mut path_ptr as *mut *const c_char).cast(),
                );
                if !path_ptr.is_null() {
                    let actual = CStr::from_ptr(path_ptr).to_string_lossy().into_owned();
                    if actual != expected_path {
                        if let Ok(rule) = CString::new(format!(
                            "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{actual}'"
                        )) {
                            (dbus.error_init)(&mut err);
                            (dbus.bus_add_match)(conn, rule.as_ptr(), &mut err);
                            if err.is_set() {
                                (dbus.error_free)(&mut err);
                            }
                        }
                        request_path = actual;
                    }
                }
            }
            (dbus.message_unref)(reply);

            let deadline = Instant::now() + Duration::from_secs(180);
            while Instant::now() < deadline {
                if (dbus.connection_read_write)(conn, 200) == 0 {
                    break;
                }
                loop {
                    let msg = (dbus.connection_pop_message)(conn);
                    if msg.is_null() {
                        break;
                    }
                    let is_resp = (dbus.message_is_signal)(
                        msg,
                        c"org.freedesktop.portal.Request".as_ptr(),
                        c"Response".as_ptr(),
                    ) != 0;
                    let matches_path = if is_resp {
                        let p = (dbus.message_get_path)(msg);
                        !p.is_null() && CStr::from_ptr(p).to_string_lossy() == request_path
                    } else {
                        false
                    };
                    let outcome = if matches_path {
                        parse_portal_response(&dbus, msg)
                    } else {
                        None
                    };
                    (dbus.message_unref)(msg);
                    if let Some(res) = outcome {
                        return res;
                    }
                }
            }

            PortalOutcome::Cancelled
        }
    }

    fn capture_via_cli_fallback(portal_reason: &str) -> Result<Option<CapturedScreenshot>> {
        static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
        let tmp = std::env::temp_dir().join(format!(
            "poe-wealth-capture-{}-{}.png",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        struct TmpGuard(PathBuf);
        impl Drop for TmpGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _guard = TmpGuard(tmp.clone());

        // 1. Wayland wlroots (Hyprland / Sway): `slurp` + `grim`
        match std::process::Command::new("slurp").output() {
            Ok(out) => {
                if !out.status.success() {
                    return Ok(None);
                }
                let geom = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if geom.is_empty() {
                    return Ok(None);
                }
                let grim = std::process::Command::new("grim")
                    .args(["-g", &geom])
                    .arg(&tmp)
                    .output()
                    .context("Failed running grim after slurp")?;
                if grim.status.success() && tmp.exists() {
                    return Ok(Some(finalize_captured_bytes(std::fs::read(&tmp)?, None)?));
                }
                return Ok(None);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {}
        }

        // 2. Desktop-native region screenshot tools
        let tmp_str = tmp.to_string_lossy().into_owned();
        let candidates: &[(&str, Vec<&str>)] = &[
            ("spectacle", vec!["-r", "-b", "-n", "-o", &tmp_str]),
            ("gnome-screenshot", vec!["-a", "-f", &tmp_str]),
            ("xfce4-screenshooter", vec!["-r", "-s", &tmp_str]),
            ("scrot", vec!["-s", &tmp_str]),
        ];
        for (bin, args) in candidates {
            match std::process::Command::new(bin).args(args).output() {
                Ok(out) => {
                    if out.status.success() && tmp.exists() {
                        let bytes = std::fs::read(&tmp)?;
                        if bytes.len() > 64 {
                            return Ok(Some(finalize_captured_bytes(bytes, None)?));
                        }
                    }
                    return Ok(None);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => continue,
            }
        }

        // 3. Flameshot raw PNG on stdout
        match std::process::Command::new("flameshot")
            .args(["gui", "--raw"])
            .output()
        {
            Ok(out) => {
                if out.status.success() && out.stdout.len() > 64 {
                    return Ok(Some(finalize_captured_bytes(out.stdout, None)?));
                }
                return Ok(None);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {}
        }

        anyhow::bail!(
            "Interactive screen capture unavailable (portal: {portal_reason}; no grim+slurp, spectacle, gnome-screenshot, or flameshot found). Paste with Ctrl+V instead."
        )
    }

    pub(super) fn capture_screen_area_linux() -> Result<Option<CapturedScreenshot>> {
        match capture_via_xdg_portal() {
            PortalOutcome::Captured(path) => {
                let bytes = std::fs::read(&path).with_context(|| {
                    format!(
                        "Could not read screenshot returned by desktop portal: {}",
                        path.display()
                    )
                })?;
                Ok(Some(finalize_captured_bytes(bytes, Some(path))?))
            }
            PortalOutcome::Cancelled => Ok(None),
            PortalOutcome::Unavailable(reason) => capture_via_cli_fallback(&reason),
        }
    }
}

#[cfg(target_os = "windows")]
mod windows_capture {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hbitmap = *mut c_void;
    type Hbrush = *mut c_void;
    type Hfont = *mut c_void;
    type Hcursor = *mut c_void;
    type Hinstance = *mut c_void;
    type Hmonitor = *mut c_void;
    type Hgdiobj = *mut c_void;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;

    const HWND_TOPMOST: Hwnd = -1isize as Hwnd;
    const HWND_NOTOPMOST: Hwnd = -2isize as Hwnd;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SW_RESTORE: i32 = 9;
    const GW_OWNER: u32 = 4;

    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;
    const CAPTUREBLT: u32 = 0x4000_0000;
    const TRANSPARENT: i32 = 1;
    const DEFAULT_CHARSET: u32 = 1;
    const CLEARTYPE_QUALITY: u32 = 5;
    const FW_SEMIBOLD: i32 = 600;
    const FW_BOLD: i32 = 700;

    const DT_CENTER: u32 = 0x0000_0001;
    const DT_VCENTER: u32 = 0x0000_0004;
    const DT_SINGLELINE: u32 = 0x0000_0020;
    const DT_CALCRECT: u32 = 0x0000_0400;
    const DT_NOPREFIX: u32 = 0x0000_0800;

    const IDC_CROSS: *const u16 = 32515usize as *const u16;
    const IDC_HAND: *const u16 = 32649usize as *const u16;

    const GWLP_USERDATA: i32 = -21;

    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_SETCURSOR: u32 = 0x0020;
    const WM_MOUSEACTIVATE: u32 = 0x0021;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CAPTURECHANGED: u32 = 0x0215;
    const WM_DPICHANGED: u32 = 0x02E0;
    const MA_ACTIVATE: isize = 1;

    const VK_RETURN: usize = 0x0D;
    const VK_ESCAPE: usize = 0x1B;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl Rect {
        fn width(self) -> i32 {
            (self.right - self.left).max(0)
        }

        fn height(self) -> i32 {
            (self.bottom - self.top).max(0)
        }

        fn contains(self, x: i32, y: i32) -> bool {
            x >= self.left && x < self.right && y >= self.top && y < self.bottom
        }

        fn from_tuple(t: (i32, i32, i32, i32)) -> Self {
            Self {
                left: t.0,
                top: t.1,
                right: t.2,
                bottom: t.3,
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: Hdc,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
        fn GetProcAddress(h_module: Hinstance, lp_proc_name: *const u8) -> *const c_void;
        fn GetCurrentProcessId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(
            hdc: Hdc,
            lprc_clip: *const Rect,
            lpfn_enum: Option<unsafe extern "system" fn(Hmonitor, Hdc, *mut Rect, isize) -> i32>,
            dw_data: isize,
        ) -> i32;
        fn GetMonitorInfoW(h_monitor: Hmonitor, lpmi: *mut MonitorInfo) -> i32;
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn LoadCursorW(h_instance: Hinstance, lp_cursor_name: *const u16) -> Hcursor;
        fn SetCursor(h_cursor: Hcursor) -> Hcursor;
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn UnregisterClassW(lp_class_name: *const u16, h_instance: Hinstance) -> i32;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: Hwnd,
            h_menu: *mut c_void,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            hwnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn BringWindowToTop(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetWindow(hwnd: Hwnd, u_cmd: u32) -> Hwnd;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn EnumWindows(
            lp_enum_func: Option<unsafe extern "system" fn(Hwnd, isize) -> i32>,
            l_param: isize,
        ) -> i32;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn SetCapture(hwnd: Hwnd) -> Hwnd;
        fn ReleaseCapture() -> i32;
        fn InvalidateRect(hwnd: Hwnd, lp_rect: *const Rect, b_erase: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn BeginPaint(hwnd: Hwnd, lp_paint: *mut PaintStruct) -> Hdc;
        fn EndPaint(hwnd: Hwnd, lp_paint: *const PaintStruct) -> i32;
        fn FillRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn DrawTextW(
            hdc: Hdc,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
        fn GetWindowLongPtrW(hwnd: Hwnd, n_index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn CreateCompatibleBitmap(hdc: Hdc, cx: i32, cy: i32) -> Hbitmap;
        fn CreateDIBSection(
            hdc: Hdc,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> Hbitmap;
        fn SelectObject(hdc: Hdc, h: Hgdiobj) -> Hgdiobj;
        fn DeleteObject(ho: Hgdiobj) -> i32;
        fn BitBlt(
            hdc: Hdc,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdc_src: Hdc,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> i32;
        fn CreateSolidBrush(color: u32) -> Hbrush;
        fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
        fn SetTextColor(hdc: Hdc, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> Hfont;
    }

    fn rgb(r: u8, g: u8, b: u8) -> u32 {
        u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
    }

    fn to_wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Opts the current capture thread into Per-Monitor V2 DPI awareness so multi-monitor
    /// setups with mixed scaling (e.g. 4K @ 150% + 1080p @ 100%) report exact physical pixels.
    struct ThreadDpiGuard {
        prev: *mut c_void,
        setter: Option<unsafe extern "system" fn(*mut c_void) -> *mut c_void>,
    }

    impl ThreadDpiGuard {
        unsafe fn enter_per_monitor_v2() -> Self {
            let user32_name = to_wide_nul("user32.dll");
            let hmod = GetModuleHandleW(user32_name.as_ptr());
            if !hmod.is_null() {
                let proc = GetProcAddress(hmod, c"SetThreadDpiAwarenessContext".as_ptr().cast());
                if !proc.is_null() {
                    let setter: unsafe extern "system" fn(*mut c_void) -> *mut c_void =
                        std::mem::transmute(proc);
                    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = (DPI_AWARENESS_CONTEXT)-4
                    let prev = setter(-4isize as *mut c_void);
                    return Self {
                        prev,
                        setter: Some(setter),
                    };
                }
            }
            Self {
                prev: std::ptr::null_mut(),
                setter: None,
            }
        }
    }

    impl Drop for ThreadDpiGuard {
        fn drop(&mut self) {
            if let Some(setter) = self.setter {
                if !self.prev.is_null() {
                    unsafe {
                        let _ = setter(self.prev);
                    }
                }
            }
        }
    }

    struct MonitorSurface {
        rect: Rect,
        hwnd: Hwnd,
        bright_dc: Hdc,
        bright_bmp: Hbitmap,
        bright_old: Hgdiobj,
        bright_bits: *mut u8,
        dim_dc: Hdc,
        dim_bmp: Hbitmap,
        dim_old: Hgdiobj,
        back_dc: Hdc,
        back_bmp: Hbitmap,
        back_old: Hgdiobj,
        font_hint: Hfont,
        font_btn: Hfont,
        font_dim: Hfont,
        scale: f32,
    }

    impl MonitorSurface {
        unsafe fn capture(screen_dc: Hdc, rect: Rect) -> Result<Self> {
            let w = rect.width();
            let h = rect.height();
            if w <= 0 || h <= 0 {
                anyhow::bail!("Monitor reported empty bounds.");
            }
            let make_dib = || -> Result<(Hdc, Hbitmap, Hgdiobj, *mut u8)> {
                let dc = CreateCompatibleDC(screen_dc);
                if dc.is_null() {
                    anyhow::bail!("CreateCompatibleDC failed");
                }
                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: w,
                        bi_height: -h, // top-down DIB
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: BI_RGB,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(
                    screen_dc,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits,
                    std::ptr::null_mut(),
                    0,
                );
                if bmp.is_null() || bits.is_null() {
                    DeleteDC(dc);
                    anyhow::bail!("CreateDIBSection failed");
                }
                let old = SelectObject(dc, bmp);
                Ok((dc, bmp, old, bits.cast::<u8>()))
            };

            let (bright_dc, bright_bmp, bright_old, bright_bits) = make_dib()?;
            let (dim_dc, dim_bmp, dim_old, dim_bits) = match make_dib() {
                Ok(v) => v,
                Err(e) => {
                    SelectObject(bright_dc, bright_old);
                    DeleteObject(bright_bmp);
                    DeleteDC(bright_dc);
                    return Err(e);
                }
            };

            let back_dc = CreateCompatibleDC(screen_dc);
            let back_bmp = CreateCompatibleBitmap(screen_dc, w, h);
            if back_dc.is_null() || back_bmp.is_null() {
                if !back_bmp.is_null() {
                    DeleteObject(back_bmp);
                }
                if !back_dc.is_null() {
                    DeleteDC(back_dc);
                }
                SelectObject(dim_dc, dim_old);
                DeleteObject(dim_bmp);
                DeleteDC(dim_dc);
                SelectObject(bright_dc, bright_old);
                DeleteObject(bright_bmp);
                DeleteDC(bright_dc);
                anyhow::bail!("CreateCompatibleBitmap failed");
            }
            let back_old = SelectObject(back_dc, back_bmp);

            // Capture this monitor's live desktop in one single hardware-accelerated BitBlt
            BitBlt(
                bright_dc,
                0,
                0,
                w,
                h,
                screen_dc,
                rect.left,
                rect.top,
                SRCCOPY | CAPTUREBLT,
            );
            let byte_len = (w as usize) * (h as usize) * 4;
            let src_slice = std::slice::from_raw_parts(bright_bits, byte_len);
            let dst_slice = std::slice::from_raw_parts_mut(dim_bits, byte_len);
            darken_bgra_pixels(src_slice, dst_slice);

            let scale = (w.min(h) as f32 / 1080.0).clamp(1.0, 2.0);
            let segoe = to_wide_nul("Segoe UI");
            let consolas = to_wide_nul("Consolas");
            let font_hint = CreateFontW(
                -(15.0 * scale).round() as i32,
                0,
                0,
                0,
                FW_SEMIBOLD,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                0,
                0,
                CLEARTYPE_QUALITY,
                0,
                segoe.as_ptr(),
            );
            let font_btn = CreateFontW(
                -(14.0 * scale).round() as i32,
                0,
                0,
                0,
                FW_BOLD,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                0,
                0,
                CLEARTYPE_QUALITY,
                0,
                segoe.as_ptr(),
            );
            let font_dim = CreateFontW(
                -(14.0 * scale).round() as i32,
                0,
                0,
                0,
                FW_BOLD,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                0,
                0,
                CLEARTYPE_QUALITY,
                0,
                consolas.as_ptr(),
            );

            Ok(Self {
                rect,
                hwnd: std::ptr::null_mut(),
                bright_dc,
                bright_bmp,
                bright_old,
                bright_bits,
                dim_dc,
                dim_bmp,
                dim_old,
                back_dc,
                back_bmp,
                back_old,
                font_hint,
                font_btn,
                font_dim,
                scale,
            })
        }

        fn bright_bytes(&self) -> &[u8] {
            let len = (self.rect.width() as usize) * (self.rect.height() as usize) * 4;
            unsafe { std::slice::from_raw_parts(self.bright_bits, len) }
        }
    }

    impl Drop for MonitorSurface {
        fn drop(&mut self) {
            unsafe {
                if !self.hwnd.is_null() {
                    DestroyWindow(self.hwnd);
                    self.hwnd = std::ptr::null_mut();
                }
                if !self.font_hint.is_null() {
                    DeleteObject(self.font_hint);
                }
                if !self.font_btn.is_null() {
                    DeleteObject(self.font_btn);
                }
                if !self.font_dim.is_null() {
                    DeleteObject(self.font_dim);
                }
                SelectObject(self.back_dc, self.back_old);
                DeleteObject(self.back_bmp);
                DeleteDC(self.back_dc);
                SelectObject(self.dim_dc, self.dim_old);
                DeleteObject(self.dim_bmp);
                DeleteDC(self.dim_dc);
                SelectObject(self.bright_dc, self.bright_old);
                DeleteObject(self.bright_bmp);
                DeleteDC(self.bright_dc);
            }
        }
    }

    struct OverlayBrushes {
        amber: Hbrush,
        amber_hover: Hbrush,
        panel_bg: Hbrush,
        cancel_bg: Hbrush,
        cancel_hover: Hbrush,
        border_subtle: Hbrush,
    }

    impl OverlayBrushes {
        unsafe fn new() -> Self {
            Self {
                amber: CreateSolidBrush(rgb(224, 138, 86)),
                amber_hover: CreateSolidBrush(rgb(242, 164, 114)),
                panel_bg: CreateSolidBrush(rgb(17, 21, 29)),
                cancel_bg: CreateSolidBrush(rgb(30, 36, 48)),
                cancel_hover: CreateSolidBrush(rgb(44, 52, 68)),
                border_subtle: CreateSolidBrush(rgb(70, 80, 98)),
            }
        }
    }

    impl Drop for OverlayBrushes {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.amber);
                DeleteObject(self.amber_hover);
                DeleteObject(self.panel_bg);
                DeleteObject(self.cancel_bg);
                DeleteObject(self.cancel_hover);
                DeleteObject(self.border_subtle);
            }
        }
    }

    struct CaptureSession {
        monitors: Vec<MonitorSurface>,
        brushes: OverlayBrushes,
        cross_cursor: Hcursor,
        hand_cursor: Hcursor,
        hint_w: Vec<u16>,
        confirm_w: Vec<u16>,
        cancel_w: Vec<u16>,
        active_mon: Option<usize>,
        dragging: bool,
        start_pt: Point,
        sel_rect: Rect,
        last_badge_rect: Rect,
        last_pill_hidden: bool,
        confirm_rect: Rect,
        cancel_rect: Rect,
        hovered_confirm: bool,
        hovered_cancel: bool,
        confirmed: bool,
    }

    struct WindowContext {
        session: Rc<RefCell<CaptureSession>>,
        mon_idx: usize,
    }

    unsafe extern "system" fn enum_monitors_proc(
        h_monitor: Hmonitor,
        _hdc: Hdc,
        _lprc: *mut Rect,
        dw_data: isize,
    ) -> i32 {
        let out = &mut *(dw_data as *mut Vec<Rect>);
        let mut info = MonitorInfo {
            cb_size: std::mem::size_of::<MonitorInfo>() as u32,
            rc_monitor: Rect::default(),
            rc_work: Rect::default(),
            dw_flags: 0,
        };
        if GetMonitorInfoW(h_monitor, &mut info) != 0 && info.rc_monitor.width() > 0 && info.rc_monitor.height() > 0 {
            out.push(info.rc_monitor);
        }
        1
    }

    fn unpack_lparam_xy(l_param: isize) -> (i32, i32) {
        let x = (l_param as i32 as i16) as i32;
        let y = (((l_param as usize) >> 16) as u16 as i16) as i32;
        (x, y)
    }

    unsafe fn draw_rect_border(hdc: Hdc, r: Rect, thickness: i32, brush: Hbrush) {
        let top = Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: (r.top + thickness).min(r.bottom),
        };
        let bot = Rect {
            left: r.left,
            top: (r.bottom - thickness).max(r.top),
            right: r.right,
            bottom: r.bottom,
        };
        let left = Rect {
            left: r.left,
            top: r.top,
            right: (r.left + thickness).min(r.right),
            bottom: r.bottom,
        };
        let right = Rect {
            left: (r.right - thickness).max(r.left),
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        FillRect(hdc, &top, brush);
        FillRect(hdc, &bot, brush);
        FillRect(hdc, &left, brush);
        FillRect(hdc, &right, brush);
    }

    unsafe fn measure_text_w(hdc: Hdc, font: Hfont, text: &[u16]) -> (i32, i32) {
        let old = SelectObject(hdc, font);
        let mut r = Rect::default();
        DrawTextW(
            hdc,
            text.as_ptr(),
            text.len() as i32,
            &mut r,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
        (r.width(), r.height())
    }

    unsafe fn paint_monitor_overlay(session: &mut CaptureSession, mon_idx: usize, hwnd: Hwnd) {
        let mut ps: PaintStruct = std::mem::zeroed();
        let paint_dc = BeginPaint(hwnd, &mut ps);
        if paint_dc.is_null() {
            return;
        }
        let dirty = ps.rc_paint;
        let dw = dirty.width();
        let dh = dirty.height();
        if dw <= 0 || dh <= 0 {
            EndPaint(hwnd, &ps);
            return;
        }

        let mon_w = session.monitors[mon_idx].rect.width();
        let mon_h = session.monitors[mon_idx].rect.height();
        let scale = session.monitors[mon_idx].scale;
        let back_dc = session.monitors[mon_idx].back_dc;
        let dim_dc = session.monitors[mon_idx].dim_dc;
        let bright_dc = session.monitors[mon_idx].bright_dc;
        let font_hint = session.monitors[mon_idx].font_hint;
        let font_btn = session.monitors[mon_idx].font_btn;
        let font_dim = session.monitors[mon_idx].font_dim;

        // 1. Copy only the dirty region of the pre-dimmed desktop onto the backbuffer
        BitBlt(back_dc, dirty.left, dirty.top, dw, dh, dim_dc, dirty.left, dirty.top, SRCCOPY);
        SetBkMode(back_dc, TRANSPARENT);

        // 2. If this monitor owns the current selection, reveal bright un-dimmed pixels + border + HUD
        let owns_sel = session.active_mon == Some(mon_idx);
        if owns_sel && session.sel_rect.width() > 0 && session.sel_rect.height() > 0 {
            let sel = session.sel_rect;
            BitBlt(
                back_dc,
                sel.left,
                sel.top,
                sel.width(),
                sel.height(),
                bright_dc,
                sel.left,
                sel.top,
                SRCCOPY,
            );
            let border_px = (2.0 * scale).round() as i32;
            draw_rect_border(back_dc, sel, border_px, session.brushes.amber);

            // Size badge (`W x H`) above top-left of selection
            let dim_txt = to_wide(&format!("{} x {}", sel.width(), sel.height()));
            let (tw, th) = measure_text_w(back_dc, font_dim, &dim_txt);
            let pad_x = (8.0 * scale).round() as i32;
            let pad_y = (4.0 * scale).round() as i32;
            let bw = tw + pad_x * 2;
            let bh = th + pad_y * 2;
            let bx = sel.left.clamp(8, (mon_w - bw - 8).max(8));
            let by = (sel.top - bh - 6).max(8);
            let mut badge_r = Rect {
                left: bx,
                top: by,
                right: bx + bw,
                bottom: by + bh,
            };
            session.last_badge_rect = badge_r;
            FillRect(back_dc, &badge_r, session.brushes.panel_bg);
            draw_rect_border(back_dc, badge_r, 1, session.brushes.amber);
            let old_f = SelectObject(back_dc, font_dim);
            SetTextColor(back_dc, rgb(244, 178, 132));
            DrawTextW(
                back_dc,
                dim_txt.as_ptr(),
                dim_txt.len() as i32,
                &mut badge_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(back_dc, old_f);

            // Floating Confirm & Scan / Cancel bar after mouse release
            if !session.dragging && sel.width() >= 16 && sel.height() >= 16 {
                let (cw, ch) = measure_text_w(back_dc, font_btn, &session.confirm_w);
                let (xw, _) = measure_text_w(back_dc, font_btn, &session.cancel_w);
                let btn_pad_x = (14.0 * scale).round() as i32;
                let bar_h = (ch + (20.0 * scale).round() as i32).max(36);
                let layout = compute_action_bar_layout(
                    (sel.left, sel.top, sel.right, sel.bottom),
                    mon_w,
                    mon_h,
                    cw + btn_pad_x * 2,
                    xw + btn_pad_x * 2,
                    bar_h,
                );
                let bar_r = Rect::from_tuple(layout.bar);
                let mut conf_r = Rect::from_tuple(layout.confirm);
                let mut canc_r = Rect::from_tuple(layout.cancel);
                session.confirm_rect = conf_r;
                session.cancel_rect = canc_r;

                FillRect(back_dc, &bar_r, session.brushes.panel_bg);
                draw_rect_border(back_dc, bar_r, 1, session.brushes.border_subtle);

                FillRect(
                    back_dc,
                    &conf_r,
                    if session.hovered_confirm {
                        session.brushes.amber_hover
                    } else {
                        session.brushes.amber
                    },
                );
                let old_f = SelectObject(back_dc, font_btn);
                SetTextColor(back_dc, rgb(16, 18, 24));
                DrawTextW(
                    back_dc,
                    session.confirm_w.as_ptr(),
                    session.confirm_w.len() as i32,
                    &mut conf_r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                FillRect(
                    back_dc,
                    &canc_r,
                    if session.hovered_cancel {
                        session.brushes.cancel_hover
                    } else {
                        session.brushes.cancel_bg
                    },
                );
                draw_rect_border(back_dc, canc_r, 1, session.brushes.border_subtle);
                SetTextColor(back_dc, rgb(214, 220, 232));
                DrawTextW(
                    back_dc,
                    session.cancel_w.as_ptr(),
                    session.cancel_w.len() as i32,
                    &mut canc_r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(back_dc, old_f);
            } else {
                session.confirm_rect = Rect::default();
                session.cancel_rect = Rect::default();
            }
        }

        // 3. Subtle centered instruction pill at top of every monitor (auto-hidden if the active
        //    selection overlaps the top band so selecting near the top edge stays unobstructed)
        let (hw, hh) = measure_text_w(back_dc, font_hint, &session.hint_w);
        let h_pad_x = (16.0 * scale).round() as i32;
        let h_pad_y = (8.0 * scale).round() as i32;
        let pill_w = (hw + h_pad_x * 2).min(mon_w - 24).max(80);
        let pill_h = hh + h_pad_y * 2;
        let px = ((mon_w - pill_w) / 2).max(12);
        let py = (18.0 * scale).round() as i32;
        let hide_pill = owns_sel
            && session.sel_rect.width() > 0
            && session.sel_rect.height() > 0
            && session.sel_rect.top < py + pill_h + 12;
        if owns_sel {
            session.last_pill_hidden = hide_pill;
        }
        if !hide_pill {
            let mut pill_r = Rect {
                left: px,
                top: py,
                right: px + pill_w,
                bottom: py + pill_h,
            };
            FillRect(back_dc, &pill_r, session.brushes.panel_bg);
            draw_rect_border(back_dc, pill_r, 1, session.brushes.amber);
            let old_f = SelectObject(back_dc, font_hint);
            SetTextColor(back_dc, rgb(235, 240, 248));
            DrawTextW(
                back_dc,
                session.hint_w.as_ptr(),
                session.hint_w.len() as i32,
                &mut pill_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(back_dc, old_f);
        }

        // 4. Atomic single-pass blit from backbuffer to screen (zero flicker, zero lag)
        BitBlt(paint_dc, dirty.left, dirty.top, dw, dh, back_dc, dirty.left, dirty.top, SRCCOPY);
        EndPaint(hwnd, &ps);
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        let ctx_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowContext;
        if ctx_ptr.is_null() {
            return DefWindowProcW(hwnd, msg, w_param, l_param);
        }
        let ctx = &*ctx_ptr;
        let mon_idx = ctx.mon_idx;

        match msg {
            WM_ERASEBKGND => 1,
            WM_DPICHANGED => 0,
            WM_MOUSEACTIVATE => MA_ACTIVATE,
            WM_SETCURSOR => {
                let s = ctx.session.borrow();
                let cursor = if s.active_mon == Some(mon_idx)
                    && !s.dragging
                    && (s.hovered_confirm || s.hovered_cancel)
                {
                    s.hand_cursor
                } else {
                    s.cross_cursor
                };
                SetCursor(cursor);
                1
            }
            WM_PAINT => {
                let mut s = ctx.session.borrow_mut();
                paint_monitor_overlay(&mut s, mon_idx, hwnd);
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = unpack_lparam_xy(l_param);
                let mut s = ctx.session.borrow_mut();
                if s.active_mon == Some(mon_idx) && !s.dragging {
                    if s.confirm_rect.contains(x, y)
                        && s.sel_rect.width() >= 16
                        && s.sel_rect.height() >= 16
                    {
                        s.confirmed = true;
                        PostQuitMessage(0);
                        return 0;
                    }
                    if s.cancel_rect.contains(x, y) {
                        s.confirmed = false;
                        PostQuitMessage(0);
                        return 0;
                    }
                }
                let prev_mon = s.active_mon;
                let mon_w = s.monitors[mon_idx].rect.width();
                let mon_h = s.monitors[mon_idx].rect.height();
                let cx = x.clamp(0, mon_w);
                let cy = y.clamp(0, mon_h);
                s.active_mon = Some(mon_idx);
                s.dragging = true;
                s.start_pt = Point { x: cx, y: cy };
                s.sel_rect = Rect {
                    left: cx,
                    top: cy,
                    right: cx,
                    bottom: cy,
                };
                s.last_badge_rect = Rect::default();
                s.last_pill_hidden = false;
                s.confirm_rect = Rect::default();
                s.cancel_rect = Rect::default();
                s.hovered_confirm = false;
                s.hovered_cancel = false;
                let prev_hwnd = prev_mon
                    .filter(|&pm| pm != mon_idx)
                    .map(|pm| s.monitors[pm].hwnd);
                drop(s);

                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
                SetCapture(hwnd);
                if let Some(ph) = prev_hwnd {
                    InvalidateRect(ph, std::ptr::null(), 0);
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_MOUSEMOVE => {
                let (x, y) = unpack_lparam_xy(l_param);
                let mut s = ctx.session.borrow_mut();
                if s.dragging && s.active_mon == Some(mon_idx) {
                    let mon_w = s.monitors[mon_idx].rect.width();
                    let mon_h = s.monitors[mon_idx].rect.height();
                    let cx = x.clamp(0, mon_w);
                    let cy = y.clamp(0, mon_h);
                    let old_r = s.sel_rect;
                    let prev_badge = s.last_badge_rect;
                    let prev_pill_hidden = s.last_pill_hidden;
                    let scale = s.monitors[mon_idx].scale;
                    let new_r = Rect {
                        left: s.start_pt.x.min(cx),
                        top: s.start_pt.y.min(cy),
                        right: s.start_pt.x.max(cx),
                        bottom: s.start_pt.y.max(cy),
                    };
                    s.sel_rect = new_r;
                    let pill_band_bottom = (110.0 * scale).round() as i32;
                    let want_pill_hidden =
                        new_r.width() > 0 && new_r.height() > 0 && new_r.top < pill_band_bottom;
                    // Dirty union rect covering old selection, new selection, previous badge, and
                    // newly painted badge (plus top band if instruction pill visibility flipped).
                    let mut left = old_r.left.min(new_r.left) - 24;
                    let mut top = old_r.top.min(new_r.top) - (96.0 * scale).round() as i32;
                    let mut right = old_r.right.max(new_r.right) + (240.0 * scale).round() as i32;
                    let mut bottom = old_r.bottom.max(new_r.bottom) + 24;
                    if prev_badge.width() > 0 && prev_badge.height() > 0 {
                        left = left.min(prev_badge.left - 8);
                        top = top.min(prev_badge.top - 8);
                        right = right.max(prev_badge.right + 8);
                        bottom = bottom.max(prev_badge.bottom + 8);
                    }
                    if want_pill_hidden != prev_pill_hidden {
                        left = 0;
                        top = 0;
                        right = mon_w;
                        bottom = bottom.max(pill_band_bottom + 16);
                    }
                    let dirty = Rect {
                        left: left.max(0),
                        top: top.max(0),
                        right: right.min(mon_w),
                        bottom: bottom.min(mon_h),
                    };
                    drop(s);
                    InvalidateRect(hwnd, &dirty, 0);
                } else if s.active_mon == Some(mon_idx) && !s.dragging {
                    let hc = s.confirm_rect.contains(x, y);
                    let hx = s.cancel_rect.contains(x, y);
                    if hc != s.hovered_confirm || hx != s.hovered_cancel {
                        s.hovered_confirm = hc;
                        s.hovered_cancel = hx;
                        let cursor = if hc || hx {
                            s.hand_cursor
                        } else {
                            s.cross_cursor
                        };
                        let bar_dirty = Rect {
                            left: s.confirm_rect.left.min(s.cancel_rect.left) - 10,
                            top: s.confirm_rect.top.min(s.cancel_rect.top) - 10,
                            right: s.confirm_rect.right.max(s.cancel_rect.right) + 10,
                            bottom: s.confirm_rect.bottom.max(s.cancel_rect.bottom) + 10,
                        };
                        drop(s);
                        SetCursor(cursor);
                        InvalidateRect(hwnd, &bar_dirty, 0);
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                let mut s = ctx.session.borrow_mut();
                if s.dragging && s.active_mon == Some(mon_idx) {
                    s.dragging = false;
                    drop(s);
                    ReleaseCapture();
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_CAPTURECHANGED => {
                let mut s = ctx.session.borrow_mut();
                if s.dragging && s.active_mon == Some(mon_idx) {
                    s.dragging = false;
                    drop(s);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_RBUTTONDOWN => 0,
            WM_RBUTTONUP => {
                let mut s = ctx.session.borrow_mut();
                s.confirmed = false;
                drop(s);
                ReleaseCapture();
                PostQuitMessage(0);
                0
            }
            WM_KEYDOWN => {
                let mut s = ctx.session.borrow_mut();
                if w_param == VK_ESCAPE {
                    s.confirmed = false;
                    drop(s);
                    ReleaseCapture();
                    PostQuitMessage(0);
                } else if w_param == VK_RETURN
                    && s.active_mon.is_some()
                    && s.sel_rect.width() >= 16
                    && s.sel_rect.height() >= 16
                {
                    s.confirmed = true;
                    drop(s);
                    ReleaseCapture();
                    PostQuitMessage(0);
                }
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// Native Win32 GDI per-monitor screen-area capture overlay:
    /// - Per-Monitor V2 DPI aware on the capture thread (fixes mixed-DPI multi-monitor offsets).
    /// - One TopMost borderless window per physical monitor (covers all screens simultaneously).
    /// - Pre-darkened DIBSection + dirty-rect double-buffered `BitBlt` (~0.1ms/frame, zero lag).
    /// - Zero PowerShell or inline C# compilation.
    pub(super) fn capture_screen_area_windows(
        lang: poe_core::i18n::AppLanguage,
    ) -> Result<Option<CapturedScreenshot>> {
        static CLASS_SEQ: AtomicU64 = AtomicU64::new(1);

        unsafe {
            let _dpi_guard = ThreadDpiGuard::enter_per_monitor_v2();

            let mut monitor_rects: Vec<Rect> = Vec::new();
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(enum_monitors_proc),
                (&mut monitor_rects as *mut Vec<Rect>) as isize,
            );
            if monitor_rects.is_empty() {
                let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                if vw <= 0 || vh <= 0 {
                    anyhow::bail!("Could not determine Windows display dimensions.");
                }
                monitor_rects.push(Rect {
                    left: vx,
                    top: vy,
                    right: vx + vw,
                    bottom: vy + vh,
                });
            }

            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                anyhow::bail!("Could not acquire Windows desktop device context.");
            }
            let mut monitors = Vec::with_capacity(monitor_rects.len());
            for rect in monitor_rects {
                if let Ok(surf) = MonitorSurface::capture(screen_dc, rect) {
                    monitors.push(surf);
                }
            }
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            if monitors.is_empty() {
                anyhow::bail!("Failed capturing Windows desktop buffers.");
            }

            let h_instance = GetModuleHandleW(std::ptr::null());
            let cross_cursor = LoadCursorW(std::ptr::null_mut(), IDC_CROSS);
            let hand_cursor = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
            let class_name = to_wide_nul(&format!(
                "PoeWealthCaptureOverlay_{}_{}",
                std::process::id(),
                CLASS_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfn_wnd_proc: Some(overlay_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: std::ptr::null_mut(),
                h_cursor: cross_cursor,
                hbr_background: std::ptr::null_mut(),
                lpsz_menu_name: std::ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: std::ptr::null_mut(),
            };
            if RegisterClassExW(&wc) == 0 {
                anyhow::bail!("Failed registering native Win32 capture overlay class.");
            }

            struct ClassGuard {
                class_name: Vec<u16>,
                h_instance: Hinstance,
            }
            impl Drop for ClassGuard {
                fn drop(&mut self) {
                    unsafe {
                        UnregisterClassW(self.class_name.as_ptr(), self.h_instance);
                    }
                }
            }
            let _class_guard = ClassGuard {
                class_name: class_name.clone(),
                h_instance,
            };

            let session = Rc::new(RefCell::new(CaptureSession {
                monitors,
                brushes: OverlayBrushes::new(),
                cross_cursor,
                hand_cursor,
                hint_w: to_wide(poe_core::i18n::t(lang, "poe2.overlay_hint")),
                confirm_w: to_wide(poe_core::i18n::t(lang, "poe2.overlay_confirm")),
                cancel_w: to_wide(poe_core::i18n::t(lang, "poe2.overlay_cancel")),
                active_mon: None,
                dragging: false,
                start_pt: Point::default(),
                sel_rect: Rect::default(),
                last_badge_rect: Rect::default(),
                last_pill_hidden: false,
                confirm_rect: Rect::default(),
                cancel_rect: Rect::default(),
                hovered_confirm: false,
                hovered_cancel: false,
                confirmed: false,
            }));

            let mut contexts: Vec<Box<WindowContext>> = Vec::new();
            struct WindowsGuard {
                session: Rc<RefCell<CaptureSession>>,
            }
            impl Drop for WindowsGuard {
                fn drop(&mut self) {
                    let hwnds: Vec<Hwnd> = {
                        let mut s = self.session.borrow_mut();
                        s.monitors
                            .iter_mut()
                            .filter_map(|m| {
                                let h = m.hwnd;
                                m.hwnd = std::ptr::null_mut();
                                (!h.is_null()).then_some(h)
                            })
                            .collect()
                    };
                    for hwnd in hwnds {
                        unsafe {
                            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                            DestroyWindow(hwnd);
                        }
                    }
                }
            }
            let _windows_guard = WindowsGuard {
                session: Rc::clone(&session),
            };

            let mon_count = session.borrow().monitors.len();
            let empty_title = to_wide_nul("");
            let mut cursor_pt = Point::default();
            GetCursorPos(&mut cursor_pt);
            let mut focus_hwnd: Hwnd = std::ptr::null_mut();

            for idx in 0..mon_count {
                let r = session.borrow().monitors[idx].rect;
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    empty_title.as_ptr(),
                    WS_POPUP,
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    h_instance,
                    std::ptr::null_mut(),
                );
                if hwnd.is_null() {
                    continue;
                }
                let mut wctx = Box::new(WindowContext {
                    session: Rc::clone(&session),
                    mon_idx: idx,
                });
                SetWindowLongPtrW(
                    hwnd,
                    GWLP_USERDATA,
                    (&mut *wctx as *mut WindowContext) as isize,
                );
                contexts.push(wctx);
                session.borrow_mut().monitors[idx].hwnd = hwnd;

                // Explicitly enforce exact physical bounds across all monitors (fixes multi-monitor clamping)
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
                InvalidateRect(hwnd, std::ptr::null(), 0);
                UpdateWindow(hwnd);
                if focus_hwnd.is_null() || r.contains(cursor_pt.x, cursor_pt.y) {
                    focus_hwnd = hwnd;
                }
            }

            if !focus_hwnd.is_null() {
                SetForegroundWindow(focus_hwnd);
                SetFocus(focus_hwnd);
            }

            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Restore and raise the main PoE Wealth window BEFORE destroying our topmost capture
            // overlay so our process still holds Windows' foreground lock over fullscreen games.
            restore_main_window_to_foreground(&session.borrow());

            // Immediately dismiss all overlay windows before PNG encoding so desktop feels instant
            drop(_windows_guard);
            drop(contexts);

            let s = session.borrow();
            if !s.confirmed {
                return Ok(None);
            }
            let Some(mon_idx) = s.active_mon else {
                return Ok(None);
            };
            let sel = s.sel_rect;
            if sel.width() < 16 || sel.height() < 16 {
                return Ok(None);
            }
            let mon = &s.monitors[mon_idx];
            let png_bytes = crop_bgra_to_png(
                mon.bright_bytes(),
                mon.rect.width() as u32,
                mon.rect.height() as u32,
                sel.left as u32,
                sel.top as u32,
                sel.width() as u32,
                sel.height() as u32,
            )?;
            let saved_path = save_screenshot_bytes_to_dir(&default_screenshots_dir(), &png_bytes)?;
            Ok(Some(finalize_captured_bytes(png_bytes, Some(saved_path))?))
        }
    }

    /// Synchronously restores and raises our process's main application window to the foreground
    /// while our capture overlay still owns the Windows foreground lock.
    unsafe fn restore_main_window_to_foreground(session: &CaptureSession) {
        struct EnumCtx {
            pid: u32,
            overlays: Vec<Hwnd>,
            found: Hwnd,
        }
        unsafe extern "system" fn enum_proc(hwnd: Hwnd, l_param: isize) -> i32 {
            let ctx = &mut *(l_param as *mut EnumCtx);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != ctx.pid || ctx.overlays.contains(&hwnd) {
                return 1;
            }
            if !GetWindow(hwnd, GW_OWNER).is_null() {
                return 1;
            }
            if IsWindowVisible(hwnd) != 0 || IsIconic(hwnd) != 0 {
                ctx.found = hwnd;
                return 0;
            }
            1
        }

        let mut ctx = EnumCtx {
            pid: GetCurrentProcessId(),
            overlays: session.monitors.iter().map(|m| m.hwnd).collect(),
            found: std::ptr::null_mut(),
        };
        EnumWindows(Some(enum_proc), (&mut ctx as *mut EnumCtx) as isize);
        if !ctx.found.is_null() {
            if IsIconic(ctx.found) != 0 {
                ShowWindow(ctx.found, SW_RESTORE);
            }
            SetWindowPos(
                ctx.found,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            BringWindowToTop(ctx.found);
            SetForegroundWindow(ctx.found);
            SetWindowPos(
                ctx.found,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
    }
}

/// Opens the desktop's native file picker without linking any GTK/Win32 GUI library dynamically.
pub fn pick_screenshot_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        match std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select PoE 2 Stash Screenshot",
                "--file-filter=Image files | *.png *.jpg *.jpeg *.webp",
            ])
            .output()
        {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(PathBuf::from(s));
                    }
                }
                // User dismissed `zenity` (exit code 1): do not open a second `kdialog` picker.
                return None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args([
                "--getopenfilename",
                ".",
                "Image Files (*.png *.jpg *.jpeg *.webp)",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        None
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let ps = r#"Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'Images|*.png;*.jpg;*.jpeg;*.webp'; if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) }"#;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// Reads an image explicitly placed on the system clipboard by the user (e.g. PrintScreen / Snip).
pub fn read_clipboard_image_bytes() -> Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        for (bin, args) in [
            ("wl-paste", &["--no-newline", "--type", "image/png"][..]),
            ("wl-paste", &["--no-newline", "--type", "image/jpeg"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "image/png", "-o"][..],
            ),
        ] {
            if let Ok(out) = std::process::Command::new(bin).args(args).output() {
                if out.status.success() && out.stdout.len() > 64 {
                    return Ok(out.stdout);
                }
            }
        }
        anyhow::bail!(
            "No image found on clipboard. Copy a screenshot first, or drag and drop a PNG/JPG file."
        )
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        static CLIP_SEQ: AtomicU64 = AtomicU64::new(1);
        struct TempFileGuard(PathBuf);
        impl Drop for TempFileGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let tmp = std::env::temp_dir().join(format!(
            "poe-wealth-clip-{}-{}.png",
            std::process::id(),
            CLIP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _guard = TempFileGuard(tmp.clone());
        let tmp_str = tmp.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $img = [System.Windows.Forms.Clipboard]::GetImage(); if ($img -ne $null) {{ $img.Save('{tmp_str}', [System.Drawing.Imaging.ImageFormat]::Png); Write-Output 'OK' }}"
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("Failed reading Windows clipboard")?;
        if out.status.success() && tmp.exists() {
            if let Ok(b) = std::fs::read(&tmp) {
                if b.len() > 64 {
                    return Ok(b);
                }
            }
        }
        anyhow::bail!(
            "No image found on clipboard. Copy a screenshot first (Win+Shift+S), or drop a PNG/JPG file."
        )
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        anyhow::bail!("Clipboard image paste is not supported on this OS; select or drop a file.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decodes_portal_file_uris_cleanly() {
        assert_eq!(
            percent_decode_file_uri(
                "file:///home/dwea/Pictures/Screenshots/Screenshot%20From%202026-12-10.png"
            ),
            Some(PathBuf::from(
                "/home/dwea/Pictures/Screenshots/Screenshot From 2026-12-10.png"
            ))
        );
        assert_eq!(
            percent_decode_file_uri("file://localhost/tmp/caf%C3%A9.png"),
            Some(PathBuf::from("/tmp/café.png"))
        );
        assert_eq!(percent_decode_file_uri("https://example.com/a.png"), None);
    }

    #[test]
    fn saves_captured_screenshots_without_overwriting_collisions() {
        let dir = std::env::temp_dir().join(format!(
            "poe-wealth-ss-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = save_screenshot_bytes_to_dir(&dir, b"fake-png-1").unwrap();
        let p2 = save_screenshot_bytes_to_dir(&dir, b"fake-png-2").unwrap();
        assert_ne!(p1, p2);
        assert_eq!(std::fs::read(&p1).unwrap(), b"fake-png-1");
        assert_eq!(std::fs::read(&p2).unwrap(), b"fake-png-2");
        assert!(default_screenshots_dir().ends_with("Screenshots"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn native_capture_bgra_darken_crop_png_and_action_bar_math_work() {
        // 4x4 synthetic BGRA monitor image with a distinct 2x2 pixel patch at (1,1)..(3,3)
        let mut bgra = vec![0u8; 4 * 4 * 4];
        for y in 0..4usize {
            for x in 0..4usize {
                let off = (y * 4 + x) * 4;
                if (1..3).contains(&x) && (1..3).contains(&y) {
                    bgra[off] = 40; // B
                    bgra[off + 1] = 120; // G
                    bgra[off + 2] = 220; // R
                    bgra[off + 3] = 255;
                } else {
                    bgra[off] = 200;
                    bgra[off + 1] = 200;
                    bgra[off + 2] = 200;
                    bgra[off + 3] = 255;
                }
            }
        }
        let mut dim = vec![0u8; bgra.len()];
        darken_bgra_pixels(&bgra, &mut dim);
        assert!(dim[0] < bgra[0] && dim[1] < bgra[1] && dim[2] < bgra[2] && dim[3] == 255);

        let png = crop_bgra_to_png(&bgra, 4, 4, 1, 1, 2, 2).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 2));
        // BGRA (40, 120, 220) -> RGBA (220, 120, 40, 255)
        assert_eq!(decoded.get_pixel(0, 0).0, [220, 120, 40, 255]);

        // Action bar flips cleanly above selection when near bottom edge of monitor
        let layout = compute_action_bar_layout((100, 1020, 500, 1070), 1920, 1080, 160, 80, 36);
        assert!(
            layout.bar.3 <= 1020,
            "Action bar should flip above near-bottom selection: {:?}",
            layout.bar
        );
        assert!(
            layout.confirm.0 >= layout.bar.0
                && layout.confirm.2 < layout.cancel.0
                && layout.cancel.2 <= layout.bar.2
        );
    }
}
