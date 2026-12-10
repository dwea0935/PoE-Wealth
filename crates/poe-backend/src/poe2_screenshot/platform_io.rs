#[cfg(target_os = "windows")]
use anyhow::Context;
use anyhow::Result;
use std::path::PathBuf;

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

