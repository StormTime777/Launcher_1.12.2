use std::path::{Path, PathBuf};

fn find_rc_toolkit_dir() -> Option<PathBuf> {
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = std::fs::read_dir(kits_bin).ok()?;

    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("x64"))
        .filter(|dir| dir.join("rc.exe").is_file())
        .collect();

    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=avatar.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("avatar.ico");

        if let Some(toolkit_dir) = find_rc_toolkit_dir() {
            res.set_toolkit_path(toolkit_dir.to_string_lossy().as_ref());
        }

        if let Err(e) = res.compile() {
            println!("cargo:warning=Не удалось встроить иконку avatar.ico: {e}");
        }
    }
}