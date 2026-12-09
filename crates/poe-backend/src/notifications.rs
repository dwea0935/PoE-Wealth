//! Cross-platform desktop goal-reached notifications.
//! - Linux: FreeDesktop D-Bus (`gdbus` / `notify-send`) + subtle PulseAudio/PipeWire chime.
//! - Windows: Pure Win32 `Shell_NotifyIconW` (`NIF_INFO` Action Center notification) + `MessageBeep`
//!   (zero subprocess or shell invocation).

pub fn send_goal_reached_notification(title: &str, body: &str) {
    let title_owned = title.to_string();
    let body_owned = body.to_string();

    #[cfg(target_os = "windows")]
    std::thread::spawn(move || {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_LARGE_ICON, NIIF_USER,
            NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, LoadIconW, HWND_MESSAGE, IDI_APPLICATION,
            MB_ICONASTERISK,
        };

        fn copy_utf16<const N: usize>(src: &str) -> [u16; N] {
            let mut buf = [0u16; N];
            for (dst, ch) in buf.iter_mut().take(N - 1).zip(src.encode_utf16()) {
                *dst = ch;
            }
            buf
        }

        let static_cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let wnd_name: Vec<u16> = "PoE Wealth\0".encode_utf16().collect();

        unsafe {
            let hinst = GetModuleHandleW(null());
            let hwnd = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                wnd_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                let _ = MessageBeep(MB_ICONASTERISK);
                return;
            }

            let mut hicon = LoadIconW(hinst, std::ptr::without_provenance::<u16>(1));
            if hicon.is_null() {
                hicon = LoadIconW(null_mut(), IDI_APPLICATION);
            }

            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
            nid.hIcon = hicon;
            nid.szTip = copy_utf16::<128>("PoE Wealth");
            nid.szInfoTitle = copy_utf16::<64>(&title_owned);
            nid.szInfo = copy_utf16::<256>(&body_owned);
            nid.Anonymous = NOTIFYICONDATAW_0 { uTimeout: 8000 };
            nid.dwInfoFlags = if hicon.is_null() {
                NIIF_INFO
            } else {
                NIIF_USER | NIIF_LARGE_ICON
            };
            nid.hBalloonIcon = hicon;

            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            let _ = MessageBeep(MB_ICONASTERISK);
            std::thread::sleep(std::time::Duration::from_secs(8));
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyWindow(hwnd);
        }
    });

    #[cfg(not(target_os = "windows"))]
    tokio::spawn(async move {
        let gdbus_ok = tokio::process::Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.Notifications",
                "--object-path",
                "/org/freedesktop/Notifications",
                "--method",
                "org.freedesktop.Notifications.Notify",
                "PoE Wealth",
                "0",
                "local.poe.wealth",
                &title_owned,
                &body_owned,
                "[]",
                "{'urgency': <byte 2>, 'resident': <true>, 'desktop-entry': <'local.poe.wealth'>, 'category': <'transfer.complete'>, 'sound-name': <'complete'>}",
                "0",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());

        if !gdbus_ok {
            let _ = tokio::process::Command::new("notify-send")
                .args([
                    "--app-name=PoE Wealth",
                    "--icon=local.poe.wealth",
                    "--urgency=critical",
                    "-h",
                    "string:desktop-entry:local.poe.wealth",
                    "-h",
                    "boolean:resident:true",
                    "-h",
                    "string:sound-name:complete",
                    &title_owned,
                    &body_owned,
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .await;
        }

        let _ = tokio::process::Command::new("canberra-gtk-play")
            .args(["-i", "complete", "-d", "PoE Wealth Goal Reached"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await;
    });
}
