use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=assets/poe-wealth.rc");
    println!("cargo:rerun-if-changed=assets/poe-wealth.ico");
    println!("cargo:rerun-if-changed=assets/poe-wealth.exe.manifest");
    if let Ok(head) = std::fs::read_to_string(".git/HEAD") {
        if let Some(ref_path) = head.trim().strip_prefix("ref: ") {
            println!("cargo:rerun-if-changed=.git/{ref_path}");
        }
    }

    let git_sha = Command::new("git")
        .args(["rev-parse", "--short=8", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "release".to_string());

    let target =
        std::env::var("TARGET").unwrap_or_else(|_| "x86_64-unknown-linux-gnu".to_string());

    let build_date = Command::new("date")
        .args(["-u", "+%Y-%m-%d"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "2026".to_string());

    println!("cargo:rustc-env=POE_WEALTH_GIT_SHA={git_sha}");
    println!("cargo:rustc-env=POE_WEALTH_TARGET={target}");
    println!("cargo:rustc-env=POE_WEALTH_BUILD_DATE={build_date}");

    // Embed Win32 PE VERSIONINFO, multi-size icon, and DPIv2/asInvoker manifest on Windows builds
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        compile_windows_resources();
    }
}

fn compile_windows_resources() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR set by cargo"));
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR set"));
    let assets_dir = manifest_dir.join("assets");
    let rc_file = assets_dir.join("poe-wealth.rc");
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "gnu" {
        let res_obj = out_dir.join("poe-wealth-res.o");
        let windres_candidates = ["x86_64-w64-mingw32-windres", "windres"];
        let mut compiled = false;
        for tool in windres_candidates {
            let status = Command::new(tool)
                .args(["-I"])
                .arg(&assets_dir)
                .args(["-O", "coff", "-i"])
                .arg(&rc_file)
                .arg("-o")
                .arg(&res_obj)
                .status();
            if let Ok(st) = status {
                if st.success() {
                    println!("cargo:rustc-link-arg={}", res_obj.display());
                    compiled = true;
                    break;
                }
            }
        }
        if !compiled {
            panic!("Failed compiling Windows PE resource file with windres (install mingw-w64)");
        }
    } else if target_env == "msvc" {
        let res_file = out_dir.join("poe-wealth.res");
        let mut rc_candidates: Vec<PathBuf> = vec![
            PathBuf::from("rc.exe"),
            PathBuf::from("rc"),
            PathBuf::from("llvm-rc"),
        ];
        // Also discover Windows SDK `rc.exe` automatically when not launched from VS Developer Prompt
        if let Ok(kits) = std::fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin") {
            let mut sdk_versions: Vec<PathBuf> = kits
                .flatten()
                .map(|e| e.path().join("x64").join("rc.exe"))
                .filter(|p| p.is_file())
                .collect();
            sdk_versions.sort();
            sdk_versions.reverse(); // newest SDK first
            rc_candidates.extend(sdk_versions);
        }
        let mut compiled = false;
        for tool in rc_candidates {
            let status = Command::new(&tool)
                .arg("/nologo")
                .arg("/I")
                .arg(&assets_dir)
                .arg("/fo")
                .arg(&res_file)
                .arg(&rc_file)
                .status();
            if let Ok(st) = status {
                if st.success() {
                    println!("cargo:rustc-link-arg={}", res_file.display());
                    compiled = true;
                    break;
                }
            }
        }
        if !compiled {
            panic!("Failed compiling Windows PE resource file with rc.exe (ensure Windows SDK is installed)");
        }
    }
}
