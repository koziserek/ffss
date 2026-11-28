//! For Windows, puts the icon into `ffss-app.exe`. Does nothing for other
//! systems.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // Explorer and the taskbar read the icon from the .exe itself. This runs
    // the resource compiler of the toolchain: windres with MinGW (also when
    // cross-compiling from Linux), rc.exe with MSVC.
    println!("cargo::rerun-if-changed=assets/windows/ffss.rc");
    println!("cargo::rerun-if-changed=assets/icon/icon.ico");
    if os == "windows" {
        embed_resource::compile_for("assets/windows/ffss.rc", ["ffss-app"], embed_resource::NONE)
            .manifest_optional()
            .expect("the icon to compile into ffss-app.exe");
    }
}
