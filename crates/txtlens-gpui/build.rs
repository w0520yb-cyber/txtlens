//! Embed the app icon + version info into the Windows exe.
//!
//! The desktop shortcut icon comes from the external txtlens.ico shipped by
//! the installer, but the window title bar / taskbar icon comes from the
//! exe's own resources — without this the exe shows the default icon.
//!
//! Only runs when the *target* is Windows (checked via
//! CARGO_CFG_TARGET_OS, since build scripts are compiled for the host);
//! macOS/Linux builds are unaffected. GNU targets use windres, MSVC uses
//! rc.exe, both via the winresource crate.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/txtlens.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // MSVC resources need rc.exe from the Windows SDK, which only exists
    // on a Windows host. Cross-checking the MSVC target from Linux/macOS
    // skips embedding (with a warning); real MSVC builds run on Windows
    // (locally or CI) and embed normally. GNU targets embed everywhere
    // via windres, including the founder's rustup GNU toolchain.
    let host_is_windows = env::var("HOST").is_ok_and(|host| host.contains("windows"));
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") && !host_is_windows {
        println!(
            "cargo:warning=skipping exe icon embed: MSVC rc.exe unavailable on non-Windows host"
        );
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../packaging/windows/txtlens.ico");
    res.set("FileDescription", "TxtLens");
    res.set("ProductName", "TxtLens");
    res.set("FileVersion", &version);
    res.set("ProductVersion", &version);
    let numeric = version
        .split(['.', '-'])
        .take(3)
        .filter_map(|part| part.parse::<u64>().ok())
        .fold(0_u64, |acc, part| (acc << 16) | (part & 0xffff))
        << 16;
    res.set_version_info(winresource::VersionInfo::FILEVERSION, numeric);
    res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, numeric);
    // No manifest here: GPUI embeds its own (gpui.rc) incl. Common
    // Controls 6 + DPI awareness; a second RT_MANIFEST would conflict.

    // GNU toolchain: windres/ar may not be on PATH (e.g. rustup's
    // self-contained mingw). Point winresource at them when found there.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        if let Some(windres) = find_gnu_tool("windres") {
            res.set_windres_path(&windres);
        }
        if let Some(ar) = find_gnu_tool("ar") {
            res.set_ar_path(&ar);
        }
    }

    // Degrade gracefully when windres/rc.exe is unavailable (cross-check
    // hosts): the exe then lacks the embedded icon but still builds.
    // Real Windows builds (founder PC / CI) have the tools and embed.
    if let Err(e) = res.compile() {
        println!("cargo:warning=skipping exe icon embed: {e}");
    }
}

/// Locate a mingw binutils tool: PATH first, then rustup's self-contained
/// toolchain directory for the target being built.
fn find_gnu_tool(name: &str) -> Option<String> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join(&exe);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
            // Cross prefix, e.g. x86_64-w64-mingw32-windres on Linux.
            if let Ok(target) = env::var("TARGET") {
                if let Some(arch) = target.split('-').next() {
                    let candidate = dir.join(format!("{arch}-w64-mingw32-{exe}"));
                    if candidate.is_file() {
                        return Some(candidate.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    let target = env::var("TARGET").ok()?;
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(sysroot) =
        std::process::Command::new(env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
            .args(["--print", "sysroot"])
            .output()
    {
        if sysroot.status.success() {
            roots.push(PathBuf::from(
                String::from_utf8_lossy(&sysroot.stdout).trim(),
            ));
        }
    }
    if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        let toolchains = PathBuf::from(home).join(".rustup").join("toolchains");
        if let Ok(entries) = std::fs::read_dir(toolchains) {
            roots.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    for root in roots {
        let candidate = root
            .join("lib")
            .join("rustlib")
            .join(&target)
            .join("bin")
            .join("self-contained")
            .join(&exe);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}
