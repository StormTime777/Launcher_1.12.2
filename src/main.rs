#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod installer;
mod runner;
mod settings;
mod ui;
mod ui_themes;
mod updater;

use anyhow::Result;
use eframe::egui;
use settings::{LauncherPaths, LauncherSettings};
use std::fs;
use std::io::Write;
use std::sync::Arc;
use ui_themes::ThemeMode;

const ICON_WHITE_BYTES: &[u8] = include_bytes!("../avatar_white.ico");
const ICON_BLACK_BYTES: &[u8] = include_bytes!("../avatar_black.ico");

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

pub fn load_window_icon(is_dark: bool) -> Option<egui::IconData> {
    let bytes = if is_dark {
        ICON_WHITE_BYTES
    } else {
        ICON_BLACK_BYTES
    };
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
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
        let initial_dark = ThemeMode::from_id(&settings.theme) == ThemeMode::Dark;

        let mut viewport = egui::ViewportBuilder::default()
            .with_title("Launcher")
            .with_inner_size([554.0, 615.0])
            .with_resizable(false)
            .with_maximize_button(false);

        if let Some(icon) = load_window_icon(initial_dark) {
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
            Box::new(move |cc| {
                #[cfg(windows)]
                {
                    apply_title_bar_theme(cc, initial_dark);
                    apply_window_icon(cc, initial_dark);
                }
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
pub fn apply_title_bar_theme<H: raw_window_handle::HasWindowHandle>(window: &H, is_dark: bool) {
    use raw_window_handle::RawWindowHandle;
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

    if let Ok(handle) = window.window_handle() {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get();
            unsafe {
                let dark_mode: i32 = if is_dark { 1 } else { 0 };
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

                // Win32 COLORREF (0x00BBGGRR)
                let caption_color: u32 = if is_dark { 0x00282323 } else { 0x00F0EAE8 };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CAPTION_COLOR,
                    &caption_color as *const _ as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );

                let text_color: u32 = if is_dark { 0x00A09696 } else { 0x00524641 };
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

#[cfg(windows)]
pub fn apply_window_icon<H: raw_window_handle::HasWindowHandle>(window: &H, is_dark: bool) {
    use raw_window_handle::RawWindowHandle;
    use std::sync::atomic::{AtomicIsize, Ordering};

    static PREV_SMALL: AtomicIsize = AtomicIsize::new(0);
    static PREV_BIG: AtomicIsize = AtomicIsize::new(0);

    #[link(name = "user32")]
    extern "system" {
        fn CreateIconFromResourceEx(
            presbits: *const u8,
            dwressize: u32,
            ficon: i32,
            dwver: u32,
            cxdesired: i32,
            cydesired: i32,
            flags: u32,
        ) -> isize;
        fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn DestroyIcon(hicon: isize) -> i32;
        fn GetSystemMetrics(nindex: i32) -> i32;
    }

    fn create_hicon_from_ico(ico_bytes: &[u8], desired_size: i32) -> isize {
        if ico_bytes.len() < 6 {
            return 0;
        }
        let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
        if count == 0 || ico_bytes.len() < 6 + count * 16 {
            return 0;
        }

        let mut best: Option<(usize, usize, i32)> = None;
        for i in 0..count {
            let off = 6 + i * 16;
            let w = if ico_bytes[off] == 0 {
                256
            } else {
                ico_bytes[off] as i32
            };
            let size = u32::from_le_bytes([
                ico_bytes[off + 8],
                ico_bytes[off + 9],
                ico_bytes[off + 10],
                ico_bytes[off + 11],
            ]) as usize;
            let img_off = u32::from_le_bytes([
                ico_bytes[off + 12],
                ico_bytes[off + 13],
                ico_bytes[off + 14],
                ico_bytes[off + 15],
            ]) as usize;

            if img_off.saturating_add(size) > ico_bytes.len() {
                continue;
            }
            let diff = (w - desired_size).abs();
            if best.map_or(true, |(_, _, best_diff)| diff < best_diff) {
                best = Some((img_off, size, diff));
            }
        }

        if let Some((img_off, size, _)) = best {
            unsafe {
                CreateIconFromResourceEx(
                    ico_bytes.as_ptr().add(img_off),
                    size as u32,
                    1,
                    0x00030000,
                    desired_size,
                    desired_size,
                    0,
                )
            }
        } else {
            0
        }
    }

    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const SM_CXICON: i32 = 11;
    const SM_CXSMICON: i32 = 49;

    let bytes = if is_dark {
        ICON_WHITE_BYTES
    } else {
        ICON_BLACK_BYTES
    };

    if let Ok(handle) = window.window_handle() {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get();
            let small_sz = unsafe { GetSystemMetrics(SM_CXSMICON).max(16) };
            let big_sz = unsafe { GetSystemMetrics(SM_CXICON).max(32) };

            let hicon_small = create_hicon_from_ico(bytes, small_sz);
            let hicon_big = create_hicon_from_ico(bytes, big_sz);

            unsafe {
                if hicon_small != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL, hicon_small);
                    let old = PREV_SMALL.swap(hicon_small, Ordering::Relaxed);
                    if old != 0 {
                        DestroyIcon(old);
                    }
                }
                if hicon_big != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG, hicon_big);
                    let old = PREV_BIG.swap(hicon_big, Ordering::Relaxed);
                    if old != 0 {
                        DestroyIcon(old);
                    }
                }
            }
        }
    }
}