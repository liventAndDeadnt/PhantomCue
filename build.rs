use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/logo_32.rgba");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = manifest_dir.join("assets").join("icon.ico");
    if !icon_path.exists() {
        return;
    }

    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let ver_major = env::var("CARGO_PKG_VERSION_MAJOR")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(0);
    let ver_minor = env::var("CARGO_PKG_VERSION_MINOR")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(1);
    let ver_patch = env::var("CARGO_PKG_VERSION_PATCH")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(0);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("phantomcue.rc");
    let res_path = out_dir.join("phantomcue.res");

    let escaped = icon_path.to_string_lossy().replace('\\', "\\\\");
    let rc_content = format!(
        "1 ICON \"{escaped}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {ver_major},{ver_minor},{ver_patch},0\n\
         PRODUCTVERSION {ver_major},{ver_minor},{ver_patch},0\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x00040004L\n\
         FILETYPE 0x00000001L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
             BLOCK \"StringFileInfo\"\n\
             BEGIN\n\
                 BLOCK \"040904b0\"\n\
                 BEGIN\n\
                     VALUE \"FileDescription\", \"PhantomCue Stealth Teleprompter\\0\"\n\
                     VALUE \"FileVersion\", \"{pkg_ver}\\0\"\n\
                     VALUE \"InternalName\", \"phantomcue\\0\"\n\
                     VALUE \"OriginalFilename\", \"phantomcue.exe\\0\"\n\
                     VALUE \"ProductName\", \"PhantomCue\\0\"\n\
                     VALUE \"ProductVersion\", \"{pkg_ver}\\0\"\n\
                 END\n\
             END\n\
             BLOCK \"VarFileInfo\"\n\
             BEGIN\n\
                 VALUE \"Translation\", 0x0409, 1200\n\
             END\n\
         END\n"
    );

    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // MSVC linker expects a .res file compiled by rc.exe or llvm-rc.exe.
    if target_env == "msvc" {
        if try_msvc_rc(Path::new("rc"), &rc_path, &res_path)
            || try_msvc_rc(Path::new("llvm-rc"), &rc_path, &res_path)
        {
            println!("cargo:rustc-link-arg={}", res_path.display());
            return;
        }
        if let Some(sdk_rc) = find_windows_kits_rc() {
            if try_msvc_rc(&sdk_rc, &rc_path, &res_path) {
                println!("cargo:rustc-link-arg={}", res_path.display());
                return;
            }
        }
    }

    // GNU / MinGW linker expects a COFF object compiled by windres / llvm-windres.
    for tool in ["llvm-windres", "windres", "x86_64-w64-mingw32-windres"] {
        if let Ok(status) = Command::new(tool)
            .arg(&rc_path)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&res_path)
            .status()
        {
            if status.success() {
                println!("cargo:rustc-link-arg={}", res_path.display());
                return;
            }
        }
    }

    println!("cargo:warning=Resource compiler not found; Windows .exe icon/version not embedded");
}

fn try_msvc_rc(tool: &Path, rc_path: &Path, res_path: &Path) -> bool {
    let is_llvm = tool
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("llvm-rc"))
        .unwrap_or(false);

    let status = if is_llvm {
        Command::new(tool)
            .arg("/FO")
            .arg(res_path)
            .arg(rc_path)
            .status()
    } else {
        Command::new(tool)
            .arg("/nologo")
            .arg("/fo")
            .arg(res_path)
            .arg(rc_path)
            .status()
    };

    status.map(|s| s.success()).unwrap_or(false)
}

fn find_windows_kits_rc() -> Option<PathBuf> {
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(&base).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|d| d.path()))
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for dir in versions {
        let candidate = dir.join("x64").join("rc.exe");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}
