#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod installer;
mod runner;
mod settings;
mod ui;
mod updater;

use anyhow::Result;
use eframe::egui;
use settings::{LauncherPaths, LauncherSettings};
use std::fs;
use std::io::Write;
use std::sync::Arc;

const APP_ICON_BYTES: &[u8] = include_bytes!("../avatar2.ico");

fn main() {
    updater::cleanup_old_binary();

    let paths = match LauncherPaths::new() {
        Ok(p) => p,
        Err(e) => {
            show_error_box(&format!("{e:?}"));
            return;
        }
    };

    if let Err(e) = run(&paths) {
        log_and_show_error(&paths, &format!("{e:?}"));
    }
}

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_BYTES).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn run(paths: &LauncherPaths) -> Result<()> {
    paths.initialize()?;
    let mut settings = paths.load_settings()?;

    let force_gui = std::env::args().any(|a| a.eq_ignore_ascii_case("--gui"));
    let no_gui = settings.no_gui && !force_gui;

    if no_gui {
        run_headless(paths, &mut settings)?;
    } else {
        let mut viewport = egui::ViewportBuilder::default()
            .with_title("Launcher")
            .with_inner_size([554.0, 615.0])
            .with_resizable(false)
            .with_maximize_button(false);

        if let Some(icon) = load_window_icon() {
            viewport = viewport.with_icon(Arc::new(icon));
        }

        let options = eframe::NativeOptions {
            viewport,
            centered: true,
            ..Default::default()
        };

        let app = ui::LauncherApp::new(paths.clone(), settings);
        eframe::run_native(
            "Launcher",
            options,
            Box::new(|cc| {
                #[cfg(windows)]
                apply_dark_title_bar(cc);
                ui::setup_fonts(&cc.egui_ctx);
                Ok(Box::new(app))
            }),
        )
        .map_err(|e| anyhow::anyhow!("Ошибка запуска GUI: {e}"))?;
    }

    Ok(())
}

fn run_headless(paths: &LauncherPaths, settings: &mut LauncherSettings) -> Result<()> {
    if settings.username.trim().is_empty() {
        anyhow::bail!("Не указан игровой ник.");
    }

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        installer::install_minecraft(paths, None).await?;

        let should_download = !settings.build_url.is_empty()
            && !settings
                .build_url
                .eq_ignore_ascii_case(&settings.installed_build_url);

        if should_download {
            downloader::download_and_install_pack(paths, &settings.build_url, false, None).await?;
            settings.installed_build_url = settings.build_url.clone();
            paths.save_settings(settings)?;
        }
        anyhow::Ok(())
    })?;

    runner::launch_minecraft(
        paths,
        &settings.username,
        settings.ram_gb,
        &settings.java_args,
        settings.use_ely_by,
    )?;
    Ok(())
}

pub fn log_and_show_error(paths: &LauncherPaths, full_error: &str) {
    let mut message = full_error.to_string();

    if let Err(log_err) = (|| -> Result<()> {
        fs::create_dir_all(&paths.game)?;
        let log_path = paths.game.join("launcher_error.log");
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)?;
        writeln!(
            f,
            "[{}]\n{}\n----------------------------------------",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            full_error
        )?;
        Ok(())
    })() {
        message.push_str(&format!("\n\nНе удалось записать лог:\n{log_err}"));
    }

    show_error_box(&message);
}

fn show_error_box(msg: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Ошибка Launcher")
        .set_description(msg)
        .show();
}

#[cfg(windows)]
fn apply_dark_title_bar(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dwattribute: u32,
            pvattribute: *const c_void,
            cbattribute: u32,
        ) -> i32;
    }

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: u32 = 19;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;

    if let Ok(handle) = cc.window_handle() {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get();
            unsafe {
                let dark_mode: i32 = 1;
                let res = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark_mode as *const _ as *const c_void,
                    std::mem::size_of::<i32>() as u32,
                );
                if res != 0 {
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE_OLD,
                        &dark_mode as *const _ as *const c_void,
                        std::mem::size_of::<i32>() as u32,
                    );
                }

                // RGB(35, 35, 40) в формате Win32 COLORREF (0x00BBGGRR)
                let caption_color: u32 = 0x00282323;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CAPTION_COLOR,
                    &caption_color as *const _ as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );

                // RGB(150, 150, 160) в формате Win32 COLORREF
                let text_color: u32 = 0x00A09696;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TEXT_COLOR,
                    &text_color as *const _ as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
    }
}