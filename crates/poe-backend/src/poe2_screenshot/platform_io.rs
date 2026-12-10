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
pub fn capture_screen_area_screenshot() -> Result<Option<CapturedScreenshot>> {
    #[cfg(target_os = "linux")]
    {
        linux_capture::capture_screen_area_linux()
    }

    #[cfg(target_os = "windows")]
    {
        windows_capture::capture_screen_area_windows()
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        anyhow::bail!("Interactive screen-area capture is not supported on this OS.")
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
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Builds the self-contained PerMonitorV2 DPI-aware PowerShell WinForms region selector.
    /// Captures the live virtual desktop (all monitors), lets the user drag a selection rectangle
    /// over the game window and confirm (Enter or Confirm button; Esc cancels), and saves the PNG
    /// straight into `save_path`.
    pub(crate) fn build_windows_area_capture_script(save_path: &Path) -> String {
        let escaped = save_path.to_string_lossy().replace('\'', "''");
        format!(
            r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class PoeWealthDpi {{
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr dpiContext);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    public static void Enable() {{
        try {{
            if (!SetProcessDpiAwarenessContext(new IntPtr(-4))) {{ SetProcessDPIAware(); }}
        }} catch {{
            try {{ SetProcessDPIAware(); }} catch {{}}
        }}
    }}
}}
"@
[PoeWealthDpi]::Enable()

$vs = [System.Windows.Forms.SystemInformation]::VirtualScreen
$bmp = New-Object System.Drawing.Bitmap($vs.Width, $vs.Height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($vs.Left, $vs.Top, 0, 0, $bmp.Size, [System.Drawing.CopyPixelOperation]::SourceCopy)
$g.Dispose()

$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = [System.Windows.Forms.FormBorderStyle]::None
$form.StartPosition = [System.Windows.Forms.FormStartPosition]::Manual
$form.Bounds = $vs
$form.TopMost = $true
$form.ShowInTaskbar = $false
$form.KeyPreview = $true
$form.Cursor = [System.Windows.Forms.Cursors]::Cross
$prop = $form.GetType().GetProperty('DoubleBuffered', [System.Reflection.BindingFlags]'Instance,NonPublic')
if ($prop) {{ $prop.SetValue($form, $true, $null) }}

$script:dragging = $false
$script:startPt = [System.Drawing.Point]::Empty
$script:selRect = [System.Drawing.Rectangle]::Empty
$script:confirmed = $false

$bar = New-Object System.Windows.Forms.Panel
$bar.Visible = $false
$bar.BackColor = [System.Drawing.Color]::FromArgb(240, 17, 21, 29)
$bar.Size = New-Object System.Drawing.Size(236, 36)
$bar.Cursor = [System.Windows.Forms.Cursors]::Default

$btnConfirm = New-Object System.Windows.Forms.Button
$btnConfirm.Text = 'Confirm && Scan (Enter)'
$btnConfirm.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
$btnConfirm.BackColor = [System.Drawing.Color]::FromArgb(224, 138, 86)
$btnConfirm.ForeColor = [System.Drawing.Color]::FromArgb(16, 18, 24)
$btnConfirm.FlatAppearance.BorderSize = 0
$btnConfirm.Font = New-Object System.Drawing.Font('Segoe UI', 9, [System.Drawing.FontStyle]::Bold)
$btnConfirm.SetBounds(6, 5, 148, 26)
$btnConfirm.Add_Click({{
    if ($script:selRect.Width -ge 16 -and $script:selRect.Height -ge 16) {{
        $script:confirmed = $true
        $form.Close()
    }}
}})

$btnCancel = New-Object System.Windows.Forms.Button
$btnCancel.Text = 'Cancel'
$btnCancel.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
$btnCancel.BackColor = [System.Drawing.Color]::FromArgb(30, 36, 48)
$btnCancel.ForeColor = [System.Drawing.Color]::FromArgb(210, 216, 228)
$btnCancel.FlatAppearance.BorderColor = [System.Drawing.Color]::FromArgb(60, 70, 88)
$btnCancel.Font = New-Object System.Drawing.Font('Segoe UI', 9)
$btnCancel.SetBounds(160, 5, 70, 26)
$btnCancel.Add_Click({{ $form.Close() }})

$bar.Controls.Add($btnConfirm)
$bar.Controls.Add($btnCancel)
$form.Controls.Add($bar)

$placeBar = {{
    if ($script:selRect.Width -ge 16 -and $script:selRect.Height -ge 16) {{
        $bx = [Math]::Max(8, [Math]::Min($vs.Width - $bar.Width - 8, $script:selRect.Right - $bar.Width))
        $by = $script:selRect.Bottom + 8
        if ($by + $bar.Height + 8 -gt $vs.Height) {{ $by = [Math]::Max(8, $script:selRect.Top - $bar.Height - 8) }}
        $bar.Location = New-Object System.Drawing.Point($bx, $by)
        $bar.Visible = $true
    }} else {{
        $bar.Visible = $false
    }}
}}

$form.Add_MouseDown({{
    param($s, $e)
    if ($e.Button -eq [System.Windows.Forms.MouseButtons]::Left) {{
        $script:dragging = $true
        $script:startPt = $e.Location
        $script:selRect = New-Object System.Drawing.Rectangle($e.X, $e.Y, 0, 0)
        $bar.Visible = $false
        $form.Invalidate()
    }}
}})

$form.Add_MouseMove({{
    param($s, $e)
    if ($script:dragging) {{
        $x = [Math]::Min($script:startPt.X, $e.X)
        $y = [Math]::Min($script:startPt.Y, $e.Y)
        $w = [Math]::Abs($e.X - $script:startPt.X)
        $h = [Math]::Abs($e.Y - $script:startPt.Y)
        $script:selRect = New-Object System.Drawing.Rectangle($x, $y, $w, $h)
        $form.Invalidate()
    }}
}})

$form.Add_MouseUp({{
    param($s, $e)
    if ($script:dragging -and $e.Button -eq [System.Windows.Forms.MouseButtons]::Left) {{
        $script:dragging = $false
        & $placeBar
        $form.Invalidate()
    }}
}})

$form.Add_KeyDown({{
    param($s, $e)
    if ($e.KeyCode -eq [System.Windows.Forms.Keys]::Escape) {{
        $script:confirmed = $false
        $form.Close()
    }} elseif ($e.KeyCode -eq [System.Windows.Forms.Keys]::Return -and $script:selRect.Width -ge 16 -and $script:selRect.Height -ge 16) {{
        $script:confirmed = $true
        $form.Close()
    }}
}})

$form.Add_Paint({{
    param($s, $e)
    $gr = $e.Graphics
    $gr.DrawImage($bmp, 0, 0)
    $dim = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(135, 10, 12, 18))
    $gr.FillRectangle($dim, 0, 0, $vs.Width, $vs.Height)
    $dim.Dispose()

    if ($script:selRect.Width -gt 0 -and $script:selRect.Height -gt 0) {{
        $gr.DrawImage($bmp, $script:selRect, $script:selRect, [System.Drawing.GraphicsUnit]::Pixel)
        $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(224, 138, 86), 2)
        $gr.DrawRectangle($pen, $script:selRect)
        $pen.Dispose()

        $dimTxt = "$($script:selRect.Width) x $($script:selRect.Height)"
        $df = New-Object System.Drawing.Font('Consolas', 9.5, [System.Drawing.FontStyle]::Bold)
        $sz = $gr.MeasureString($dimTxt, $df)
        $ty = [Math]::Max(8, $script:selRect.Top - [int]$sz.Height - 8)
        $bg = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(225, 17, 21, 29))
        $fg = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(244, 178, 132))
        $gr.FillRectangle($bg, $script:selRect.Left, $ty, [int]$sz.Width + 10, [int]$sz.Height + 4)
        $gr.DrawString($dimTxt, $df, $fg, $script:selRect.Left + 5, $ty + 2)
        $df.Dispose(); $bg.Dispose(); $fg.Dispose()
    }}

    $hint = 'Drag over your PoE 2 stash tab, then press Enter or Confirm & Scan (Esc to cancel)'
    $hf = New-Object System.Drawing.Font('Segoe UI', 10, [System.Drawing.FontStyle]::Bold)
    $hsz = $gr.MeasureString($hint, $hf)
    $prim = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $hx = ($prim.Left - $vs.Left) + [int](($prim.Width - $hsz.Width) / 2)
    $hy = ($prim.Top - $vs.Top) + 20
    $hbg = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(230, 17, 21, 29))
    $hpen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(180, 224, 138, 86), 1)
    $hfg = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(235, 240, 248))
    $gr.FillRectangle($hbg, $hx - 14, $hy - 6, [int]$hsz.Width + 28, [int]$hsz.Height + 12)
    $gr.DrawRectangle($hpen, $hx - 14, $hy - 6, [int]$hsz.Width + 28, [int]$hsz.Height + 12)
    $gr.DrawString($hint, $hf, $hfg, $hx, $hy)
    $hf.Dispose(); $hbg.Dispose(); $hpen.Dispose(); $hfg.Dispose()
}})

$form.Add_Shown({{ $form.Activate() }})
[void]$form.ShowDialog()

if ($script:confirmed -and $script:selRect.Width -ge 16 -and $script:selRect.Height -ge 16) {{
    $crop = $bmp.Clone($script:selRect, $bmp.PixelFormat)
    $dir = [System.IO.Path]::GetDirectoryName('{escaped}')
    if ($dir) {{ [void][System.IO.Directory]::CreateDirectory($dir) }}
    $crop.Save('{escaped}', [System.Drawing.Imaging.ImageFormat]::Png)
    $crop.Dispose()
    Write-Output 'CAPTURED'
}} else {{
    Write-Output 'CANCELLED'
}}
$bmp.Dispose()
"#
        )
    }

    pub(super) fn capture_screen_area_windows() -> Result<Option<CapturedScreenshot>> {
        let dir = default_screenshots_dir();
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("Could not create screenshots directory {}", dir.display()))?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let mut save_path = dir.join(format!("poe-wealth-{stamp}.png"));
        for suffix in 1..100u32 {
            if !save_path.exists() {
                break;
            }
            save_path = dir.join(format!("poe-wealth-{stamp}-{suffix}.png"));
        }

        let ps = build_windows_area_capture_script(&save_path);
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("Failed launching Windows screen-area capture overlay")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            anyhow::bail!(
                "Screen-area capture failed: {}",
                if stderr.is_empty() {
                    "PowerShell exited with an error".to_string()
                } else {
                    stderr
                }
            );
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.lines().any(|l| l.trim() == "CAPTURED") && save_path.exists() {
            let bytes = std::fs::read(&save_path)?;
            return Ok(Some(finalize_captured_bytes(bytes, Some(save_path))?));
        }
        Ok(None)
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
}
