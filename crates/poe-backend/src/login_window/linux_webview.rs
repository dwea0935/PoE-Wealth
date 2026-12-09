//! Runtime `dlopen` multi-WebKitGTK sign-in window loader for Linux.
//!
//! Keeps the single `poe-wealth` ELF binary completely free of compile-time `gtk` / `webkitgtk`
//! `DT_NEEDED` dependencies (pure `libc` / `libm` / `libgcc_s` just like `eframe`/`winit`), while
//! dynamically discovering whichever embedded WebKitGTK generation is installed on the user's distro:
//!   1. `WebKitGTK 6.0` + `GTK 4` (`libwebkitgtk-6.0.so.4`, `libgtk-4.so.1`)
//!   2. `WebKit2GTK 5.0` + `GTK 4` (`libwebkit2gtk-5.0.so.0`, `libgtk-4.so.1`)
//!   3. `WebKit2GTK 4.1` + `GTK 3` (`libwebkit2gtk-4.1.so.0`, `libgtk-3.so.0`)
//!   4. `WebKit2GTK 4.0` + `GTK 3` (`libwebkit2gtk-4.0.so.37`, `libgtk-3.so.0`)
//!
//! Only runs inside the isolated `poe-wealth --login-window` child process.

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr, CString};
use std::io::Write;
use std::ptr::{null, null_mut};

use super::{
    decide_capture_step, emit_login_result, is_login_or_auth_path, is_poe_host, CaptureStep,
    DomProbe, AUTH_PROBE_JS, POE_ACCOUNT_URL, POE_LOGIN_URL,
};

const G_APPLICATION_NON_UNIQUE: c_int = 1 << 5;
const GTK_ORIENTATION_HORIZONTAL: c_int = 0;
const GTK_ORIENTATION_VERTICAL: c_int = 1;
const GTK_STYLE_PROVIDER_PRIORITY_APPLICATION: c_uint = 600;
const PANGO_ELLIPSIZE_END: c_int = 3;
const WEBKIT_LOAD_FINISHED: c_int = 3;
const G_TYPE_BOOLEAN: usize = 5 << 2;
const G_TYPE_OBJECT: usize = 20 << 2;

const LOGIN_CSS: &str = "\
window { background-color: #0b0d11; color: #eceff4; } \
.login-bar { background-color: #101319; border-bottom: 1px solid #232936; padding: 10px 14px; } \
.login-title { color: #d4a95b; font-weight: 600; font-size: 12px; } \
.login-status { color: #94a0b4; font-size: 12px; } \
.login-btn { background-color: #151921; color: #eceff4; border: 1px solid #384154; border-radius: 5px; padding: 4px 10px; font-size: 12px; } \
.login-btn:hover { background-color: #1d222e; }\0";

#[repr(C)]
struct GList {
    data: *mut c_void,
    next: *mut GList,
    prev: *mut GList,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct GValue {
    g_type: usize,
    data: [u64; 2],
}

type GCallback = unsafe extern "C" fn();
type GClosureNotify = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
type GSourceFunc = unsafe extern "C" fn(*mut c_void) -> c_int;
type GAsyncReadyCallback = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
type GDestroyNotify = unsafe extern "C" fn(*mut c_void);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum GtkGen {
    Gtk4,
    Gtk3,
}

struct WebKitCandidate {
    label: &'static str,
    gtk_gen: GtkGen,
    soup_so: &'static str,
    jsc_so: &'static str,
    gtk_so: &'static str,
    webkit_so: &'static str,
}

const CANDIDATES: &[WebKitCandidate] = &[
    WebKitCandidate {
        label: "WebKitGTK 6.0 (GTK4)",
        gtk_gen: GtkGen::Gtk4,
        soup_so: "libsoup-3.0.so.0",
        jsc_so: "libjavascriptcoregtk-6.0.so.1",
        gtk_so: "libgtk-4.so.1",
        webkit_so: "libwebkitgtk-6.0.so.4",
    },
    WebKitCandidate {
        label: "WebKit2GTK 5.0 (GTK4)",
        gtk_gen: GtkGen::Gtk4,
        soup_so: "libsoup-3.0.so.0",
        jsc_so: "libjavascriptcoregtk-5.0.so.0",
        gtk_so: "libgtk-4.so.1",
        webkit_so: "libwebkit2gtk-5.0.so.0",
    },
    WebKitCandidate {
        label: "WebKit2GTK 4.1 (GTK3)",
        gtk_gen: GtkGen::Gtk3,
        soup_so: "libsoup-3.0.so.0",
        jsc_so: "libjavascriptcoregtk-4.1.so.0",
        gtk_so: "libgtk-3.so.0",
        webkit_so: "libwebkit2gtk-4.1.so.0",
    },
    WebKitCandidate {
        label: "WebKit2GTK 4.0 (GTK3)",
        gtk_gen: GtkGen::Gtk3,
        soup_so: "libsoup-2.4.so.1",
        jsc_so: "libjavascriptcoregtk-4.0.so.18",
        gtk_so: "libgtk-3.so.0",
        webkit_so: "libwebkit2gtk-4.0.so.37",
    },
];

/// Declares a dynamically-loaded C function table and generates its `load(&[*mut c_void]) -> Option<Self>`
/// resolver in one place, avoiding field/type/symbol-name triplication across GTK3/GTK4/WebKit tables.
macro_rules! define_dyn_table {
    (
        struct $name:ident {
            $( $req:ident ($req_sym:literal) : $req_ty:ty, )*
            $( ; optional: $( $opt:ident ($opt_sym:literal) : $opt_ty:ty, )* )?
        }
    ) => {
        struct $name {
            $( $req: $req_ty, )*
            $( $( $opt: Option<$opt_ty>, )* )?
        }

        impl $name {
            unsafe fn load(hs: &[*mut c_void]) -> Option<Self> {
                Some(Self {
                    $( $req: load_sym(hs, $req_sym)?, )*
                    $( $( $opt: load_sym(hs, $opt_sym), )* )?
                })
            }
        }
    };
}

define_dyn_table! {
    struct Gtk4Api {
        init_check("gtk_init_check"): unsafe extern "C" fn() -> c_int,
        window_set_child("gtk_window_set_child"): unsafe extern "C" fn(*mut c_void, *mut c_void),
        window_present("gtk_window_present"): unsafe extern "C" fn(*mut c_void),
        box_append("gtk_box_append"): unsafe extern "C" fn(*mut c_void, *mut c_void),
        widget_add_css_class("gtk_widget_add_css_class"): unsafe extern "C" fn(*mut c_void, *const c_char),
        css_load_from_data("gtk_css_provider_load_from_data"): unsafe extern "C" fn(*mut c_void, *const c_char, isize),
        gdk_display_get_default("gdk_display_get_default"): unsafe extern "C" fn() -> *mut c_void,
        style_add_provider_for_display("gtk_style_context_add_provider_for_display"): unsafe extern "C" fn(*mut c_void, *mut c_void, c_uint),
        webkit_network_session_new_ephemeral("webkit_network_session_new_ephemeral"): unsafe extern "C" fn() -> *mut c_void,
        webkit_network_session_get_cookie_manager("webkit_network_session_get_cookie_manager"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        webkit_web_view_get_type("webkit_web_view_get_type"): unsafe extern "C" fn() -> usize,
    }
}

define_dyn_table! {
    struct Gtk3Api {
        init_check("gtk_init_check"): unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
        container_add("gtk_container_add"): unsafe extern "C" fn(*mut c_void, *mut c_void),
        widget_show_all("gtk_widget_show_all"): unsafe extern "C" fn(*mut c_void),
        box_pack_start("gtk_box_pack_start"): unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, c_int, c_uint),
        widget_get_style_context("gtk_widget_get_style_context"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        style_context_add_class("gtk_style_context_add_class"): unsafe extern "C" fn(*mut c_void, *const c_char),
        css_load_from_data("gtk_css_provider_load_from_data"): unsafe extern "C" fn(*mut c_void, *const c_char, isize, *mut *mut c_void) -> c_int,
        gdk_screen_get_default("gdk_screen_get_default"): unsafe extern "C" fn() -> *mut c_void,
        style_add_provider_for_screen("gtk_style_context_add_provider_for_screen"): unsafe extern "C" fn(*mut c_void, *mut c_void, c_uint),
        webkit_web_context_new_ephemeral("webkit_web_context_new_ephemeral"): unsafe extern "C" fn() -> *mut c_void,
        webkit_web_context_get_cookie_manager("webkit_web_context_get_cookie_manager"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        webkit_web_view_new_with_context("webkit_web_view_new_with_context"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        webkit_web_view_new_with_related_view("webkit_web_view_new_with_related_view"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    }
}

enum GtkSpecificApi {
    Gtk4(Gtk4Api),
    Gtk3(Gtk3Api),
}

define_dyn_table! {
    struct JsEvalModern {
        evaluate("webkit_web_view_evaluate_javascript"): unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            isize,
            *const c_char,
            *const c_char,
            *mut c_void,
            GAsyncReadyCallback,
            *mut c_void,
        ),
        finish("webkit_web_view_evaluate_javascript_finish"): unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> *mut c_void,
    }
}

define_dyn_table! {
    struct JsEvalLegacy {
        run("webkit_web_view_run_javascript"): unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            GAsyncReadyCallback,
            *mut c_void,
        ),
        finish("webkit_web_view_run_javascript_finish"): unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> *mut c_void,
        result_get_js_value("webkit_javascript_result_get_js_value"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        result_unref("webkit_javascript_result_unref"): unsafe extern "C" fn(*mut c_void),
    }
}

enum JsEvalApi {
    Modern(JsEvalModern),
    Legacy(JsEvalLegacy),
}

define_dyn_table! {
    struct CommonApi {
        g_free("g_free"): unsafe extern "C" fn(*mut c_void),
        g_timeout_add("g_timeout_add"): unsafe extern "C" fn(c_uint, GSourceFunc, *mut c_void) -> c_uint,
        g_list_free_full("g_list_free_full"): unsafe extern "C" fn(*mut GList, GDestroyNotify),
        g_object_unref("g_object_unref"): unsafe extern "C" fn(*mut c_void),
        g_object_new_with_properties("g_object_new_with_properties"): unsafe extern "C" fn(usize, c_uint, *mut *const c_char, *const GValue) -> *mut c_void,
        g_object_set_property("g_object_set_property"): unsafe extern "C" fn(*mut c_void, *const c_char, *const GValue),
        g_value_init("g_value_init"): unsafe extern "C" fn(*mut GValue, usize) -> *mut GValue,
        g_value_set_boolean("g_value_set_boolean"): unsafe extern "C" fn(*mut GValue, c_int),
        g_value_set_object("g_value_set_object"): unsafe extern "C" fn(*mut GValue, *mut c_void),
        g_value_unset("g_value_unset"): unsafe extern "C" fn(*mut GValue),
        g_signal_connect_data("g_signal_connect_data"): unsafe extern "C" fn(*mut c_void, *const c_char, GCallback, *mut c_void, GClosureNotify, c_int) -> c_ulong,
        g_application_run("g_application_run"): unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char) -> c_int,
        g_application_quit("g_application_quit"): unsafe extern "C" fn(*mut c_void),
        gtk_application_new("gtk_application_new"): unsafe extern "C" fn(*const c_char, c_int) -> *mut c_void,
        gtk_application_window_new("gtk_application_window_new"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        gtk_settings_get_default("gtk_settings_get_default"): unsafe extern "C" fn() -> *mut c_void,
        gtk_css_provider_new("gtk_css_provider_new"): unsafe extern "C" fn() -> *mut c_void,
        gtk_window_set_title("gtk_window_set_title"): unsafe extern "C" fn(*mut c_void, *const c_char),
        gtk_window_set_default_size("gtk_window_set_default_size"): unsafe extern "C" fn(*mut c_void, c_int, c_int),
        gtk_window_close("gtk_window_close"): unsafe extern "C" fn(*mut c_void),
        gtk_box_new("gtk_box_new"): unsafe extern "C" fn(c_int, c_int) -> *mut c_void,
        gtk_label_new("gtk_label_new"): unsafe extern "C" fn(*const c_char) -> *mut c_void,
        gtk_label_set_text("gtk_label_set_text"): unsafe extern "C" fn(*mut c_void, *const c_char),
        gtk_label_set_xalign("gtk_label_set_xalign"): unsafe extern "C" fn(*mut c_void, f32),
        gtk_label_set_ellipsize("gtk_label_set_ellipsize"): unsafe extern "C" fn(*mut c_void, c_int),
        gtk_button_new_with_label("gtk_button_new_with_label"): unsafe extern "C" fn(*const c_char) -> *mut c_void,
        gtk_widget_set_hexpand("gtk_widget_set_hexpand"): unsafe extern "C" fn(*mut c_void, c_int),
        gtk_widget_set_vexpand("gtk_widget_set_vexpand"): unsafe extern "C" fn(*mut c_void, c_int),
        webkit_web_view_load_uri("webkit_web_view_load_uri"): unsafe extern "C" fn(*mut c_void, *const c_char),
        webkit_web_view_get_uri("webkit_web_view_get_uri"): unsafe extern "C" fn(*mut c_void) -> *const c_char,
        webkit_web_view_get_settings("webkit_web_view_get_settings"): unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        webkit_settings_set_enable_javascript("webkit_settings_set_enable_javascript"): unsafe extern "C" fn(*mut c_void, c_int),
        webkit_settings_set_javascript_can_open_windows_automatically("webkit_settings_set_javascript_can_open_windows_automatically"): unsafe extern "C" fn(*mut c_void, c_int),
        webkit_cookie_manager_get_cookies("webkit_cookie_manager_get_cookies"): unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, GAsyncReadyCallback, *mut c_void),
        webkit_cookie_manager_get_cookies_finish("webkit_cookie_manager_get_cookies_finish"): unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> *mut GList,
        jsc_value_is_string("jsc_value_is_string"): unsafe extern "C" fn(*mut c_void) -> c_int,
        jsc_value_to_string("jsc_value_to_string"): unsafe extern "C" fn(*mut c_void) -> *mut c_char,
        soup_cookie_get_name("soup_cookie_get_name"): unsafe extern "C" fn(*mut c_void) -> *const c_char,
        soup_cookie_get_value("soup_cookie_get_value"): unsafe extern "C" fn(*mut c_void) -> *const c_char,
        soup_cookie_free("soup_cookie_free"): GDestroyNotify,
        ; optional:
        g_error_free("g_error_free"): unsafe extern "C" fn(*mut c_void),
        g_source_remove("g_source_remove"): unsafe extern "C" fn(c_uint) -> c_int,
    }
}

struct DynWebKitApi {
    label: &'static str,
    c: CommonApi,
    js_eval: JsEvalApi,
    gtk: GtkSpecificApi,
}

impl DynWebKitApi {
    unsafe fn init_display(&self) -> bool {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => (g4.init_check)() != 0,
            GtkSpecificApi::Gtk3(g3) => (g3.init_check)(null_mut(), null_mut()) != 0,
        }
    }

    unsafe fn free_error(&self, err: *mut c_void) {
        if !err.is_null() {
            if let Some(f) = self.c.g_error_free {
                f(err);
            }
        }
    }

    unsafe fn connect_signal<F: Copy>(
        &self,
        instance: *mut c_void,
        signal: &CStr,
        callback: F,
        data: *mut c_void,
        destroy: GClosureNotify,
    ) {
        debug_assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<GCallback>());
        let cb: GCallback = std::mem::transmute_copy(&callback);
        (self.c.g_signal_connect_data)(instance, signal.as_ptr(), cb, data, destroy, 0);
    }

    unsafe fn construct_object_with_obj_prop(
        &self,
        gtype: usize,
        prop_name: &CStr,
        obj_val: *mut c_void,
    ) -> *mut c_void {
        let mut gval = GValue {
            g_type: 0,
            data: [0, 0],
        };
        (self.c.g_value_init)(&mut gval, G_TYPE_OBJECT);
        (self.c.g_value_set_object)(&mut gval, obj_val);
        let mut names = [prop_name.as_ptr()];
        let obj = (self.c.g_object_new_with_properties)(gtype, 1, names.as_mut_ptr(), &gval);
        (self.c.g_value_unset)(&mut gval);
        obj
    }

    unsafe fn add_css_class(&self, widget: *mut c_void, class_c: &CStr) {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => (g4.widget_add_css_class)(widget, class_c.as_ptr()),
            GtkSpecificApi::Gtk3(g3) => {
                let ctx = (g3.widget_get_style_context)(widget);
                if !ctx.is_null() {
                    (g3.style_context_add_class)(ctx, class_c.as_ptr());
                }
            }
        }
    }

    unsafe fn apply_css(&self) {
        let css = (self.c.gtk_css_provider_new)();
        let css_len = (LOGIN_CSS.len() - 1) as isize;
        let css_ptr = LOGIN_CSS.as_ptr() as *const c_char;
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => {
                (g4.css_load_from_data)(css, css_ptr, css_len);
                let display = (g4.gdk_display_get_default)();
                if !display.is_null() {
                    (g4.style_add_provider_for_display)(
                        display,
                        css,
                        GTK_STYLE_PROVIDER_PRIORITY_APPLICATION,
                    );
                }
            }
            GtkSpecificApi::Gtk3(g3) => {
                let mut err: *mut c_void = null_mut();
                let _ = (g3.css_load_from_data)(css, css_ptr, css_len, &mut err);
                self.free_error(err);
                let screen = (g3.gdk_screen_get_default)();
                if !screen.is_null() {
                    (g3.style_add_provider_for_screen)(
                        screen,
                        css,
                        GTK_STYLE_PROVIDER_PRIORITY_APPLICATION,
                    );
                }
            }
        }
        (self.c.g_object_unref)(css);
    }

    unsafe fn create_ephemeral_webview(&self) -> (*mut c_void, *mut c_void, *mut c_void) {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => {
                let sess = (g4.webkit_network_session_new_ephemeral)();
                let cm = (g4.webkit_network_session_get_cookie_manager)(sess);
                let wv = self.construct_object_with_obj_prop(
                    (g4.webkit_web_view_get_type)(),
                    c"network-session",
                    sess,
                );
                (sess, cm, wv)
            }
            GtkSpecificApi::Gtk3(g3) => {
                let ctx = (g3.webkit_web_context_new_ephemeral)();
                let cm = (g3.webkit_web_context_get_cookie_manager)(ctx);
                let wv = (g3.webkit_web_view_new_with_context)(ctx);
                (ctx, cm, wv)
            }
        }
    }

    unsafe fn create_popup_webview(&self, parent_view: *mut c_void) -> *mut c_void {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => self.construct_object_with_obj_prop(
                (g4.webkit_web_view_get_type)(),
                c"related-view",
                parent_view,
            ),
            GtkSpecificApi::Gtk3(g3) => (g3.webkit_web_view_new_with_related_view)(parent_view),
        }
    }

    unsafe fn set_window_child(&self, window: *mut c_void, child: *mut c_void) {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => (g4.window_set_child)(window, child),
            GtkSpecificApi::Gtk3(g3) => (g3.container_add)(window, child),
        }
    }

    unsafe fn present_window(&self, window: *mut c_void) {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => (g4.window_present)(window),
            GtkSpecificApi::Gtk3(g3) => (g3.widget_show_all)(window),
        }
    }

    unsafe fn box_append(&self, container: *mut c_void, child: *mut c_void, expand: bool) {
        match &self.gtk {
            GtkSpecificApi::Gtk4(g4) => (g4.box_append)(container, child),
            GtkSpecificApi::Gtk3(g3) => {
                let flag = c_int::from(expand);
                (g3.box_pack_start)(container, child, flag, flag, 0);
            }
        }
    }

    unsafe fn read_jsc_string(&self, jsc_val: *mut c_void) -> Option<String> {
        if jsc_val.is_null() || (self.c.jsc_value_is_string)(jsc_val) == 0 {
            return None;
        }
        let s_ptr = (self.c.jsc_value_to_string)(jsc_val);
        if s_ptr.is_null() {
            return None;
        }
        let s = CStr::from_ptr(s_ptr).to_string_lossy().into_owned();
        (self.c.g_free)(s_ptr as *mut c_void);
        Some(s)
    }

    unsafe fn eval_js(
        &self,
        webview: *mut c_void,
        script_c: &CStr,
        script_len: usize,
        cb_data: *mut c_void,
    ) {
        match &self.js_eval {
            JsEvalApi::Modern(m) => {
                (m.evaluate)(
                    webview,
                    script_c.as_ptr(),
                    script_len as isize,
                    null(),
                    null(),
                    null_mut(),
                    on_js_evaluated,
                    cb_data,
                );
            }
            JsEvalApi::Legacy(l) => {
                (l.run)(
                    webview,
                    script_c.as_ptr(),
                    null_mut(),
                    on_js_evaluated,
                    cb_data,
                );
            }
        }
    }

    unsafe fn finish_js_string(
        &self,
        source_obj: *mut c_void,
        res: *mut c_void,
        err: &mut *mut c_void,
    ) -> Option<String> {
        match &self.js_eval {
            JsEvalApi::Modern(m) => {
                let jsc_val = (m.finish)(source_obj, res, err);
                let out = self.read_jsc_string(jsc_val);
                if !jsc_val.is_null() {
                    (self.c.g_object_unref)(jsc_val);
                }
                out
            }
            JsEvalApi::Legacy(l) => {
                let js_res = (l.finish)(source_obj, res, err);
                if js_res.is_null() {
                    return None;
                }
                let out = self.read_jsc_string((l.result_get_js_value)(js_res));
                (l.result_unref)(js_res);
                out
            }
        }
    }

    unsafe fn load_uri(&self, webview: *mut c_void, url: &str) {
        if let Ok(u) = CString::new(url) {
            (self.c.webkit_web_view_load_uri)(webview, u.as_ptr());
        }
    }

    unsafe fn close_and_quit(&self, win: *mut c_void, app: *mut c_void) {
        if !win.is_null() {
            (self.c.gtk_window_close)(win);
        }
        if !app.is_null() {
            (self.c.g_application_quit)(app);
        }
    }

    unsafe fn query_cookies(&self, cm: *mut c_void, url: &CStr, cb: CookieCbData) {
        let ptr = Box::into_raw(Box::new(cb));
        (self.c.webkit_cookie_manager_get_cookies)(
            cm,
            url.as_ptr(),
            null_mut(),
            on_cookies_ready,
            ptr as *mut c_void,
        );
    }
}

struct DlHandleGuard {
    handles: Vec<*mut c_void>,
    disarmed: bool,
}

impl DlHandleGuard {
    fn new() -> Self {
        Self {
            handles: Vec::with_capacity(7),
            disarmed: false,
        }
    }

    unsafe fn open(&mut self, soname: &str) -> Option<*mut c_void> {
        let c = CString::new(soname).ok()?;
        let h = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if h.is_null() {
            return None;
        }
        self.handles.push(h);
        Some(h)
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for DlHandleGuard {
    fn drop(&mut self) {
        if !self.disarmed {
            for h in self.handles.drain(..).rev() {
                unsafe {
                    libc::dlclose(h);
                }
            }
        }
    }
}

unsafe fn promote_lib_global(soname: &str) -> bool {
    let Ok(c) = CString::new(soname) else {
        return false;
    };
    let h = libc::dlopen(
        c.as_ptr(),
        libc::RTLD_NOW | libc::RTLD_GLOBAL | libc::RTLD_NOLOAD,
    );
    if !h.is_null() {
        return true;
    }
    !libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL).is_null()
}

unsafe fn load_sym<T: Copy>(handles: &[*mut c_void], name: &str) -> Option<T> {
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*mut c_void>());
    let c = CString::new(name).ok()?;
    for &h in handles {
        let p = libc::dlsym(h, c.as_ptr());
        if !p.is_null() {
            return Some(std::mem::transmute_copy(&p));
        }
    }
    None
}

unsafe fn load_candidate_api(cand: &WebKitCandidate, promote_global: bool) -> Option<DynWebKitApi> {
    // Open the top-level WebKit `.so` FIRST with RTLD_LOCAL so missing libraries or symbol
    // mismatches never pollute global scope, and partial opens are cleanly closed on failure.
    let sonames = [
        cand.webkit_so,
        cand.gtk_so,
        cand.jsc_so,
        cand.soup_so,
        "libgio-2.0.so.0",
        "libgobject-2.0.so.0",
        "libglib-2.0.so.0",
    ];
    let mut guard = DlHandleGuard::new();
    let mut hs = [null_mut(); 7];
    for (slot, soname) in hs.iter_mut().zip(sonames.iter()) {
        *slot = guard.open(soname)?;
    }

    let js_eval = if let Some(modern) = JsEvalModern::load(&hs) {
        JsEvalApi::Modern(modern)
    } else {
        JsEvalApi::Legacy(JsEvalLegacy::load(&hs)?)
    };
    let gtk = match cand.gtk_gen {
        GtkGen::Gtk4 => GtkSpecificApi::Gtk4(Gtk4Api::load(&hs)?),
        GtkGen::Gtk3 => GtkSpecificApi::Gtk3(Gtk3Api::load(&hs)?),
    };
    let c = CommonApi::load(&hs)?;

    if promote_global {
        for soname in sonames {
            if !promote_lib_global(soname) {
                return None;
            }
        }
        guard.disarm();
    }
    Some(DynWebKitApi {
        label: cand.label,
        c,
        js_eval,
        gtk,
    })
}

/// Non-GUI symbol probe used by unit tests to verify installed WebKitGTK generations resolve cleanly.
#[cfg(test)]
pub fn probe_available_webkit_backends() -> Vec<&'static str> {
    let mut found = Vec::new();
    for cand in CANDIDATES {
        if unsafe { load_candidate_api(cand, false) }.is_some() {
            found.push(cand.label);
        }
    }
    found
}

struct LoginState {
    api: DynWebKitApi,
    app: Cell<*mut c_void>,
    window: Cell<*mut c_void>,
    webview: Cell<*mut c_void>,
    status_lbl: Cell<*mut c_void>,
    cookie_mgr: Cell<*mut c_void>,
    ephemeral_owner: Cell<*mut c_void>,
    emitted: Cell<bool>,
    navigated_to_account: Cell<bool>,
    probe_in_flight: Cell<bool>,
    timeout_id: Cell<c_uint>,
}

struct EvalCbData {
    st: *const LoginState,
    manual: bool,
}

struct CookieCbData {
    st: *const LoginState,
    manual: bool,
    account_name: Option<String>,
    checked_apex: bool,
}

unsafe fn set_status(st: &LoginState, msg: &str) {
    let lbl = st.status_lbl.get();
    if !lbl.is_null() {
        if let Ok(c) = CString::new(msg) {
            (st.api.c.gtk_label_set_text)(lbl, c.as_ptr());
        }
    }
}

unsafe fn current_uri(st: &LoginState) -> String {
    let wv = st.webview.get();
    if wv.is_null() {
        return String::new();
    }
    let ptr = (st.api.c.webkit_web_view_get_uri)(wv);
    if ptr.is_null() {
        String::new()
    } else {
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }
}

unsafe fn extract_poesessid_from_glist(api: &DynWebKitApi, list: *mut GList) -> Option<String> {
    let mut cur = list;
    while !cur.is_null() {
        let cookie = (*cur).data;
        if !cookie.is_null() {
            let n_ptr = (api.c.soup_cookie_get_name)(cookie);
            let v_ptr = (api.c.soup_cookie_get_value)(cookie);
            if !n_ptr.is_null()
                && !v_ptr.is_null()
                && CStr::from_ptr(n_ptr).to_bytes() == b"POESESSID"
            {
                let val = CStr::from_ptr(v_ptr).to_string_lossy();
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        cur = (*cur).next;
    }
    None
}

unsafe extern "C" fn on_cookies_ready(
    source_obj: *mut c_void,
    res: *mut c_void,
    user_data: *mut c_void,
) {
    let cb = Box::from_raw(user_data as *mut CookieCbData);
    let st = &*cb.st;
    if st.emitted.get() {
        return;
    }

    let mut err: *mut c_void = null_mut();
    let list = (st.api.c.webkit_cookie_manager_get_cookies_finish)(source_obj, res, &mut err);
    let found = if !err.is_null() {
        st.api.free_error(err);
        if cb.checked_apex {
            set_status(st, "Could not read browser cookies. Try Verify Login again.");
            return;
        }
        None
    } else {
        let f = extract_poesessid_from_glist(&st.api, list);
        if !list.is_null() {
            (st.api.c.g_list_free_full)(list, st.api.c.soup_cookie_free);
        }
        f
    };

    if found.is_none() && !cb.checked_apex {
        st.api.query_cookies(
            source_obj,
            c"https://pathofexile.com/",
            CookieCbData {
                st: cb.st,
                manual: cb.manual,
                account_name: cb.account_name,
                checked_apex: true,
            },
        );
        return;
    }

    let mut nav = st.navigated_to_account.get();
    match decide_capture_step(found, cb.account_name.as_deref().unwrap_or(""), &mut nav, cb.manual) {
        CaptureStep::Wait => {}
        CaptureStep::NavigateAccount(status_msg) => {
            st.navigated_to_account.set(nav);
            set_status(st, status_msg);
            st.api.load_uri(st.webview.get(), POE_ACCOUNT_URL);
        }
        CaptureStep::Complete(result) => {
            st.emitted.set(true);
            emit_login_result(&result);
            st.api.close_and_quit(st.window.get(), st.app.get());
        }
    }
}

unsafe extern "C" fn on_js_evaluated(
    source_obj: *mut c_void,
    res: *mut c_void,
    user_data: *mut c_void,
) {
    let cb = Box::from_raw(user_data as *mut EvalCbData);
    let st = &*cb.st;
    st.probe_in_flight.set(false);
    if st.emitted.get() {
        return;
    }

    let mut err: *mut c_void = null_mut();
    let json_str = st.api.finish_js_string(source_obj, res, &mut err);
    if !err.is_null() {
        st.api.free_error(err);
        return;
    }

    let Some(probe) = json_str.and_then(|s| serde_json::from_str::<DomProbe>(&s).ok()) else {
        return;
    };
    if !probe.logged_in {
        if cb.manual {
            set_status(st, "Not signed in yet. Finish Path of Exile login first.");
        }
        return;
    }

    set_status(st, "Authenticated, capturing session cookie...");
    let cm = st.cookie_mgr.get();
    if cm.is_null() {
        return;
    }
    let account_name =
        (!probe.account.trim().is_empty()).then(|| probe.account.trim().to_string());
    st.api.query_cookies(
        cm,
        c"https://www.pathofexile.com/",
        CookieCbData {
            st: cb.st,
            manual: cb.manual,
            account_name,
            checked_apex: false,
        },
    );
}

unsafe fn run_auth_probe(st_ptr: *const LoginState, manual: bool) {
    let st = &*st_ptr;
    if st.emitted.get() || (!manual && st.probe_in_flight.get()) {
        return;
    }
    let uri = current_uri(st);
    if !is_poe_host(&uri) {
        if manual {
            set_status(
                st,
                "Complete sign-in and wait until redirected back to pathofexile.com.",
            );
        }
        return;
    }
    if !manual && is_login_or_auth_path(&uri) {
        return;
    }
    let wv = st.webview.get();
    if wv.is_null() {
        return;
    }
    let Ok(script_c) = CString::new(AUTH_PROBE_JS) else {
        return;
    };
    st.probe_in_flight.set(true);
    let cb = Box::into_raw(Box::new(EvalCbData { st: st_ptr, manual }));
    st.api.eval_js(wv, &script_c, AUTH_PROBE_JS.len(), cb as *mut c_void);
}

unsafe extern "C" fn on_load_changed(
    _webview: *mut c_void,
    load_event: c_int,
    user_data: *mut c_void,
) {
    if load_event == WEBKIT_LOAD_FINISHED {
        run_auth_probe(user_data as *const LoginState, false);
    }
}

unsafe extern "C" fn on_verify_clicked(_btn: *mut c_void, user_data: *mut c_void) {
    let st_ptr = user_data as *const LoginState;
    let st = &*st_ptr;
    let uri = current_uri(st);
    if is_poe_host(&uri) && !is_login_or_auth_path(&uri) {
        run_auth_probe(st_ptr, true);
    } else {
        st.api.load_uri(st.webview.get(), POE_ACCOUNT_URL);
    }
}

unsafe extern "C" fn on_cancel_clicked(_btn: *mut c_void, user_data: *mut c_void) {
    let st = &*(user_data as *const LoginState);
    st.api.close_and_quit(st.window.get(), st.app.get());
}

unsafe extern "C" fn on_periodic_tick(user_data: *mut c_void) -> c_int {
    let st_ptr = user_data as *const LoginState;
    let st = &*st_ptr;
    if st.emitted.get() {
        return 0; // G_SOURCE_REMOVE
    }
    run_auth_probe(st_ptr, false);
    1 // G_SOURCE_CONTINUE
}

struct PopupWinCtx {
    st: *const LoginState,
    popup_win: *mut c_void,
}

unsafe extern "C" fn on_popup_ready_to_show(_wv: *mut c_void, user_data: *mut c_void) {
    let ctx = &*(user_data as *const PopupWinCtx);
    (&*ctx.st).api.present_window(ctx.popup_win);
}

unsafe extern "C" fn on_popup_close(_wv: *mut c_void, user_data: *mut c_void) {
    let ctx = &*(user_data as *const PopupWinCtx);
    if !ctx.popup_win.is_null() {
        ((&*ctx.st).api.c.gtk_window_close)(ctx.popup_win);
    }
}

unsafe extern "C" fn free_popup_ctx(data: *mut c_void, _closure: *mut c_void) {
    if !data.is_null() {
        let _ = Box::from_raw(data as *mut PopupWinCtx);
    }
}

unsafe extern "C" fn on_popup_destroy(_win: *mut c_void, _user_data: *mut c_void) {}

unsafe extern "C" fn on_create_popup(
    parent_view: *mut c_void,
    _nav_action: *mut c_void,
    user_data: *mut c_void,
) -> *mut c_void {
    let st_ptr = user_data as *const LoginState;
    let st = &*st_ptr;
    let popup_view = st.api.create_popup_webview(parent_view);
    if popup_view.is_null() {
        return null_mut();
    }
    (st.api.c.gtk_widget_set_hexpand)(popup_view, 1);
    (st.api.c.gtk_widget_set_vexpand)(popup_view, 1);

    let popup_win = (st.api.c.gtk_application_window_new)(st.app.get());
    (st.api.c.gtk_window_set_title)(popup_win, c"Sign in".as_ptr());
    (st.api.c.gtk_window_set_default_size)(popup_win, 640, 720);
    st.api.set_window_child(popup_win, popup_view);

    let pctx = Box::into_raw(Box::new(PopupWinCtx {
        st: st_ptr,
        popup_win,
    })) as *mut c_void;
    // Free `PopupWinCtx` strictly via `GClosureNotify` when `popup_win` is destroyed so neither
    // WM-close nor JS `window.close()` can leak or double-free it.
    st.api.connect_signal(
        popup_win,
        c"destroy",
        on_popup_destroy as unsafe extern "C" fn(*mut c_void, *mut c_void),
        pctx,
        Some(free_popup_ctx),
    );
    st.api.connect_signal(
        popup_view,
        c"ready-to-show",
        on_popup_ready_to_show as unsafe extern "C" fn(*mut c_void, *mut c_void),
        pctx,
        None,
    );
    st.api.connect_signal(
        popup_view,
        c"close",
        on_popup_close as unsafe extern "C" fn(*mut c_void, *mut c_void),
        pctx,
        None,
    );
    popup_view
}

unsafe extern "C" fn on_app_activate(app: *mut c_void, user_data: *mut c_void) {
    let st = &*(user_data as *const LoginState);
    st.app.set(app);

    let settings = (st.api.c.gtk_settings_get_default)();
    if !settings.is_null() {
        let mut gval = GValue {
            g_type: 0,
            data: [0, 0],
        };
        (st.api.c.g_value_init)(&mut gval, G_TYPE_BOOLEAN);
        (st.api.c.g_value_set_boolean)(&mut gval, 1);
        (st.api.c.g_object_set_property)(
            settings,
            c"gtk-application-prefer-dark-theme".as_ptr(),
            &gval,
        );
        (st.api.c.g_value_unset)(&mut gval);
    }

    st.api.apply_css();

    let (ephemeral_owner, cookie_mgr, webview) = st.api.create_ephemeral_webview();
    st.ephemeral_owner.set(ephemeral_owner);
    st.cookie_mgr.set(cookie_mgr);
    st.webview.set(webview);

    (st.api.c.gtk_widget_set_hexpand)(webview, 1);
    (st.api.c.gtk_widget_set_vexpand)(webview, 1);

    let wk_settings = (st.api.c.webkit_web_view_get_settings)(webview);
    if !wk_settings.is_null() {
        (st.api.c.webkit_settings_set_enable_javascript)(wk_settings, 1);
        (st.api
            .c
            .webkit_settings_set_javascript_can_open_windows_automatically)(wk_settings, 1);
    }

    st.api.connect_signal(
        webview,
        c"create",
        on_create_popup as unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void,
        user_data,
        None,
    );

    let bar = (st.api.c.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 10);
    st.api.add_css_class(bar, c"login-bar");

    let badge = (st.api.c.gtk_label_new)(c"POE WEALTH".as_ptr());
    st.api.add_css_class(badge, c"login-title");

    let status_lbl = (st.api.c.gtk_label_new)(
        c"Sign in with Steam, Epic, or Path of Exile credentials. Window closes automatically once authenticated.".as_ptr(),
    );
    st.api.add_css_class(status_lbl, c"login-status");
    (st.api.c.gtk_widget_set_hexpand)(status_lbl, 1);
    (st.api.c.gtk_label_set_xalign)(status_lbl, 0.0);
    (st.api.c.gtk_label_set_ellipsize)(status_lbl, PANGO_ELLIPSIZE_END);
    st.status_lbl.set(status_lbl);

    let check_btn = (st.api.c.gtk_button_new_with_label)(c"Verify Login".as_ptr());
    st.api.add_css_class(check_btn, c"login-btn");

    let cancel_btn = (st.api.c.gtk_button_new_with_label)(c"Cancel".as_ptr());
    st.api.add_css_class(cancel_btn, c"login-btn");

    let root = (st.api.c.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 0);
    for (widget, expand) in [
        (badge, false),
        (status_lbl, true),
        (check_btn, false),
        (cancel_btn, false),
    ] {
        st.api.box_append(bar, widget, expand);
    }
    st.api.box_append(root, bar, false);
    st.api.box_append(root, webview, true);

    let window = (st.api.c.gtk_application_window_new)(app);
    (st.api.c.gtk_window_set_title)(window, c"Sign in to Path of Exile - PoE Wealth".as_ptr());
    (st.api.c.gtk_window_set_default_size)(window, 980, 740);
    st.window.set(window);
    st.api.set_window_child(window, root);

    st.api.connect_signal(
        webview,
        c"load-changed",
        on_load_changed as unsafe extern "C" fn(*mut c_void, c_int, *mut c_void),
        user_data,
        None,
    );
    st.api.connect_signal(
        check_btn,
        c"clicked",
        on_verify_clicked as unsafe extern "C" fn(*mut c_void, *mut c_void),
        user_data,
        None,
    );
    st.api.connect_signal(
        cancel_btn,
        c"clicked",
        on_cancel_clicked as unsafe extern "C" fn(*mut c_void, *mut c_void),
        user_data,
        None,
    );

    st.timeout_id
        .set((st.api.c.g_timeout_add)(1200, on_periodic_tick, user_data));
    st.api.load_uri(webview, POE_LOGIN_URL);
    st.api.present_window(window);
}

/// Probes installed WebKitGTK generations (`6.0` -> `5.0` -> `4.1` -> `4.0`) at runtime via
/// `dlopen` and opens the isolated native sign-in window if any generation + display is available.
/// Returns `Ok(true)` if a native WebKitGTK window ran, or `Ok(false)` to fall back to browser CDP.
pub fn try_run_webkit_login() -> anyhow::Result<bool> {
    let mut loaded_gtk4 = false;
    for cand in CANDIDATES {
        // Never attempt to load GTK3 into a process that already loaded GTK4 symbols (avoids GLib GType SIGABRT).
        if loaded_gtk4 && cand.gtk_gen != GtkGen::Gtk4 {
            break;
        }
        // Probe with RTLD_LOCAL first, then promote loaded handles to RTLD_GLOBAL once all symbols resolve.
        let Some(api) = (unsafe { load_candidate_api(cand, true) }) else {
            continue;
        };
        if cand.gtk_gen == GtkGen::Gtk4 {
            loaded_gtk4 = true;
        }
        if !unsafe { api.init_display() } {
            continue;
        }

        let _ = writeln!(
            std::io::stderr(),
            "PoE Wealth login: using runtime {}",
            api.label
        );

        let state = Box::new(LoginState {
            api,
            app: Cell::new(null_mut()),
            window: Cell::new(null_mut()),
            webview: Cell::new(null_mut()),
            status_lbl: Cell::new(null_mut()),
            cookie_mgr: Cell::new(null_mut()),
            ephemeral_owner: Cell::new(null_mut()),
            emitted: Cell::new(false),
            navigated_to_account: Cell::new(false),
            probe_in_flight: Cell::new(false),
            timeout_id: Cell::new(0),
        });

        unsafe {
            let app = (state.api.c.gtk_application_new)(
                c"local.poe.wealth.login".as_ptr(),
                G_APPLICATION_NON_UNIQUE,
            );
            if app.is_null() {
                continue;
            }
            let st_ptr = (&*state as *const LoginState) as *mut c_void;
            state.api.connect_signal(
                app,
                c"activate",
                on_app_activate as unsafe extern "C" fn(*mut c_void, *mut c_void),
                st_ptr,
                None,
            );
            (state.api.c.g_application_run)(app, 0, null_mut());
            let tid = state.timeout_id.get();
            if tid != 0 {
                if let Some(remove_src) = state.api.c.g_source_remove {
                    remove_src(tid);
                }
            }
            let eph = state.ephemeral_owner.get();
            if !eph.is_null() {
                (state.api.c.g_object_unref)(eph);
            }
            (state.api.c.g_object_unref)(app);
        }
        return Ok(true);
    }

    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_dlopen_resolves_installed_webkitgtk_generations() {
        let backends = probe_available_webkit_backends();
        // Verify every discovered backend resolved its complete GObject + GTK + JSC + Soup + WebKit symbol table
        for b in &backends {
            assert!(b.contains("WebKit"), "Unexpected backend label: {b}");
        }
        unsafe {
            let h6 = libc::dlopen(
                c"libwebkitgtk-6.0.so.4".as_ptr(),
                libc::RTLD_LAZY | libc::RTLD_LOCAL,
            );
            if !h6.is_null() {
                libc::dlclose(h6);
                assert!(
                    backends.iter().any(|b| b.contains("6.0")),
                    "libwebkitgtk-6.0.so.4 is present on host, so full symbol table must resolve; got: {backends:?}"
                );
            }
            let h41 = libc::dlopen(
                c"libwebkit2gtk-4.1.so.0".as_ptr(),
                libc::RTLD_LAZY | libc::RTLD_LOCAL,
            );
            if !h41.is_null() {
                libc::dlclose(h41);
                assert!(
                    backends.iter().any(|b| b.contains("4.1")),
                    "libwebkit2gtk-4.1.so.0 is present on host, so full symbol table must resolve; got: {backends:?}"
                );
            }
        }
    }
}
