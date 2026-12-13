use super::crash_view::{CrashViewAction, CrashViewState};
use super::settings_view::{render_settings_view, SettingsAction, SettingsViewState};
use super::skin_preview::SkinPreview;
use super::themes::{Theme, ThemeMode};
use super::widgets::titlebar_button;
use crate::downloader::download_and_install_pack;
use crate::installer::{ensure_optifine, install_minecraft, ProgressUpdate};
use crate::runner::{launch_minecraft, CrashDetails, LaunchOutcome};
use crate::settings::{LauncherPaths, LauncherSettings, RamRecommendation};
use crate::updater::{check_for_update, download_and_apply_update, UpdateInfo, CURRENT_VERSION};
use eframe::egui::{self, RichText, Rounding, Vec2};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;
use sysinfo::System;

const SETTINGS_SIZE: Vec2 = Vec2::new(554.0, 675.0);
const PROGRESS_SIZE: Vec2 = Vec2::new(420.0, 162.0);
const CRASH_SIZE: Vec2 = Vec2::new(520.0, 390.0);
const TITLEBAR_HEIGHT: f32 = 32.0;

pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), egui::FontData::from_owned(bytes));

        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.insert(0, "segoe_ui".to_owned());
        }
    }

    ctx.set_fonts(fonts);
}

fn load_icon_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR))
}

pub(super) fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
}

pub(super) fn open_log_file(paths: &LauncherPaths) {
    if !paths.log_file.exists() {
        paths.write_log("Лог-файл открыт пользователем.");
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("notepad")
            .arg(&paths.log_file)
            .spawn();
    }
}

fn resize_and_center(ctx: &egui::Context, target_size: Vec2) {
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));

    let pos = ctx.input(|i| {
        let vp = i.viewport();
        if let Some(mon) = vp.monitor_size {
            Some(egui::Pos2::new(
                ((mon.x - target_size.x) * 0.5).max(0.0),
                ((mon.y - target_size.y) * 0.5).max(0.0),
            ))
        } else if let Some(rect) = vp.outer_rect {
            let c = rect.center();
            Some(egui::Pos2::new(
                (c.x - target_size.x * 0.5).max(0.0),
                (c.y - target_size.y * 0.5).max(0.0),
            ))
        } else {
            None
        }
    });

    if let Some(p) = pos {
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(p));
    }
}

enum WorkerEvent {
    Progress(ProgressUpdate),
    GameStarted,
    Done,
    Crashed(CrashDetails),
    Error(String),
}

enum Screen {
    Settings,
    Installing {
        percent: u8,
        status: String,
        rx: Receiver<WorkerEvent>,
    },
    Crash(CrashViewState),
}

pub struct LauncherApp {
    paths: LauncherPaths,
    settings: LauncherSettings,
    theme_mode: ThemeMode,
    force_update: bool,
    max_system_ram: u32,
    ram_rec: RamRecommendation,
    warning: Option<String>,
    available_update: Option<UpdateInfo>,
    update_check_rx: Option<Receiver<Option<UpdateInfo>>>,
    icon_white: Option<egui::TextureHandle>,
    icon_black: Option<egui::TextureHandle>,
    icons_loaded: bool,
    skin_preview: SkinPreview,
    hidden_in_background: bool,
    screen: Screen,
}

impl LauncherApp {
    pub fn new(paths: LauncherPaths, settings: LauncherSettings) -> Self {
        let mut sys = System::new();
        sys.refresh_memory();
        let total_gb = ((sys.total_memory() / (1024 * 1024 * 1024)) as u32).clamp(1, 32);
        let ram_rec = paths.recommend_ram(total_gb);

        let mut settings = settings;
        if settings.auto_ram {
            settings.ram_gb = ram_rec.recommended_gb;
        }
        settings.ram_gb = settings.ram_gb.clamp(1, total_gb);
        let theme_mode = ThemeMode::from_id(&settings.theme);

        let (upd_tx, upd_rx) = mpsc::channel::<Option<UpdateInfo>>();
        std::thread::spawn(move || {
            let found = tokio::runtime::Runtime::new()
                .ok()
                .and_then(|rt| rt.block_on(check_for_update()).ok().flatten());
            let _ = upd_tx.send(found);
        });

        let skin_preview = SkinPreview::new(settings.use_ely_by, &settings.username);

        Self {
            paths,
            settings,
            theme_mode,
            force_update: false,
            max_system_ram: total_gb,
            ram_rec,
            warning: None,
            available_update: None,
            update_check_rx: Some(upd_rx),
            icon_white: None,
            icon_black: None,
            icons_loaded: false,
            skin_preview,
            hidden_in_background: false,
            screen: Screen::Settings,
        }
    }

    fn return_to_settings(&mut self, ctx: &egui::Context) {
        self.hidden_in_background = false;
        self.ram_rec = self.paths.recommend_ram(self.max_system_ram);
        if let Ok(saved) = self.paths.load_settings() {
            self.settings.ram_gb = saved.ram_gb.clamp(1, self.max_system_ram);
            self.settings.auto_ram = saved.auto_ram;
        }
        let target_h = if self.available_update.is_some() {
            SETTINGS_SIZE.y + 55.0
        } else {
            SETTINGS_SIZE.y
        };
        resize_and_center(ctx, Vec2::new(SETTINGS_SIZE.x, target_h));
        self.screen = Screen::Settings;
    }

    fn show_crash_screen(&mut self, ctx: &egui::Context, details: CrashDetails) {
        self.hidden_in_background = false;
        let _ = crate::append_error_log(&self.paths, &details.summary);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        resize_and_center(ctx, CRASH_SIZE);

        self.screen = Screen::Crash(CrashViewState::new(details));
    }

    fn render_custom_titlebar(&self, ctx: &egui::Context, theme: &Theme) {
        egui::TopBottomPanel::top("custom_titlebar")
            .exact_height(TITLEBAR_HEIGHT)
            .show_separator_line(false)
            .frame(
                egui::Frame::none()
                    .fill(theme.header)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let btn_w = 38.0;
                let drag_rect = egui::Rect::from_min_max(
                    bar_rect.min,
                    egui::Pos2::new(bar_rect.max.x - btn_w * 2.0, bar_rect.max.y),
                );
                let drag_resp = ui.interact(
                    drag_rect,
                    ui.id().with("titlebar_drag"),
                    egui::Sense::click_and_drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(12.0);

                        let tex = if theme.is_dark {
                            self.icon_white.as_ref()
                        } else {
                            self.icon_black.as_ref()
                        };

                        if let Some(tex) = tex {
                            let (icon_box, _) = ui.allocate_exact_size(
                                Vec2::new(16.0, TITLEBAR_HEIGHT),
                                egui::Sense::hover(),
                            );
                            let img_rect =
                                egui::Rect::from_center_size(icon_box.center(), Vec2::splat(16.0));
                            egui::Image::new(tex).paint_at(ui, img_rect);
                            ui.add_space(8.0);
                        }

                        ui.label(RichText::new("Launcher").size(12.5).color(theme.title));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            if titlebar_button(
                                ui,
                                Vec2::new(btn_w, TITLEBAR_HEIGHT),
                                theme,
                                true,
                            )
                            .on_hover_text("Закрыть")
                            .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                std::process::exit(0);
                            }

                            if titlebar_button(
                                ui,
                                Vec2::new(btn_w, TITLEBAR_HEIGHT),
                                theme,
                                false,
                            )
                            .on_hover_text("Свернуть")
                            .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                        });
                    });
                });
            });
    }

    fn start_update(&mut self, ctx: &egui::Context, info: UpdateInfo) {
        let (tx, rx) = mpsc::channel::<WorkerEvent>();
        let paths = self.paths.clone();
        let ctx_clone = ctx.clone();

        std::thread::spawn(move || {
            let rt = match tokio::runtime::Runtime::new() {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(e.to_string()));
                    ctx_clone.request_repaint();
                    return;
                }
            };

            let tx_cb = tx.clone();
            let ctx_cb = ctx_clone.clone();
            let cb = Arc::new(move |upd: ProgressUpdate| {
                let _ = tx_cb.send(WorkerEvent::Progress(upd));
                ctx_cb.request_repaint();
            });

            if let Err(e) = rt.block_on(download_and_apply_update(&paths, &info, Some(cb))) {
                let _ = tx.send(WorkerEvent::Error(format!("{e:?}")));
                ctx_clone.request_repaint();
            }
        });

        resize_and_center(ctx, PROGRESS_SIZE);

        self.screen = Screen::Installing {
            percent: 0,
            status: "Подготовка обновления...".to_string(),
            rx,
        };
    }

    fn reinstall_core_and_launch(&mut self, ctx: &egui::Context) {
        self.paths
            .write_log("Запущена переустановка ядра (versions, libraries, natives)...");

        for dir in [&self.paths.versions, &self.paths.libraries, &self.paths.natives] {
            if dir.exists() {
                if let Err(e) = std::fs::remove_dir_all(dir) {
                    self.warning = Some(format!(
                        "Не удалось очистить {}: {e}",
                        dir.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    return;
                }
            }
        }

        if let Err(e) = self.paths.initialize() {
            self.warning = Some(format!("Ошибка подготовки директорий: {e}"));
            return;
        }

        self.start_launch(ctx);
    }

    fn start_launch(&mut self, ctx: &egui::Context) {
        self.settings.username = self.settings.username.trim().to_string();
        self.settings.build_url = self.settings.build_url.trim().trim_matches('"').to_string();
        self.settings.java_args = self.settings.java_args.trim().to_string();
        self.settings.theme = self.theme_mode.id().to_string();

        if self.settings.username.is_empty() {
            self.warning = Some("Введи игровой ник.".to_string());
            return;
        }
        self.warning = None;

        if self.settings.auto_ram {
            self.ram_rec = self.paths.recommend_ram(self.max_system_ram);
            self.settings.ram_gb = self.ram_rec.recommended_gb;
        }

        if let Err(e) = self.paths.save_settings(&self.settings) {
            self.warning = Some(format!("Ошибка сохранения настроек: {e}"));
            return;
        }

        let (tx, rx) = mpsc::channel::<WorkerEvent>();
        let paths = self.paths.clone();
        let mut settings = self.settings.clone();
        let force_update = self.force_update;
        let max_system_ram = self.max_system_ram;
        let ctx_clone = ctx.clone();

        std::thread::spawn(move || {
            let rt = match tokio::runtime::Runtime::new() {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(e.to_string()));
                    ctx_clone.request_repaint();
                    return;
                }
            };

            let tx_cb = tx.clone();
            let ctx_cb = ctx_clone.clone();
            let cb = Arc::new(move |upd: ProgressUpdate| {
                let _ = tx_cb.send(WorkerEvent::Progress(upd));
                ctx_cb.request_repaint();
            });

            let result = rt.block_on(async {
                install_minecraft(&paths, Some(cb.clone())).await?;

                let should_download = !settings.build_url.is_empty()
                    && (force_update
                        || !settings
                            .build_url
                            .eq_ignore_ascii_case(&settings.installed_build_url));

                if should_download {
                    download_and_install_pack(
                        &paths,
                        &settings.build_url,
                        force_update,
                        Some(cb.clone()),
                    )
                    .await?;
                    settings.installed_build_url = settings.build_url.clone();
                    if settings.auto_ram {
                        let rec = paths.recommend_ram(max_system_ram);
                        settings.ram_gb = rec.recommended_gb;
                    }
                    paths.save_settings(&settings)?;
                }

                ensure_optifine(&paths, Some(cb.clone())).await?;

                cb(ProgressUpdate {
                    percent: 100,
                    status: "Запуск Minecraft...".to_string(),
                });

                let tx_started = tx.clone();
                let ctx_started = ctx_clone.clone();
                let on_spawned = Box::new(move || {
                    let _ = tx_started.send(WorkerEvent::GameStarted);
                    ctx_started.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    ctx_started.request_repaint();
                });

                launch_minecraft(
                    &paths,
                    &settings.username,
                    settings.ram_gb,
                    &settings.java_args,
                    settings.use_ely_by,
                    Some(on_spawned),
                )
            });

            match result {
                Ok(LaunchOutcome::Clean) => {
                    let _ = tx.send(WorkerEvent::Done);
                    std::process::exit(0);
                }
                Ok(LaunchOutcome::Crashed(details)) => {
                    let _ = tx.send(WorkerEvent::Crashed(details));
                    ctx_clone.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx_clone.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx_clone.request_repaint();
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(format!("{e:?}")));
                    ctx_clone.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx_clone.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx_clone.request_repaint();
                }
            }
        });

        resize_and_center(ctx, PROGRESS_SIZE);

        self.hidden_in_background = false;
        self.screen = Screen::Installing {
            percent: 0,
            status: "Подготовка...".to_string(),
            rx,
        };
    }

    fn poll_background_worker(&mut self, ctx: &egui::Context) -> bool {
        let mut crashed: Option<CrashDetails> = None;
        let mut error_msg: Option<String> = None;

        if let Screen::Installing { rx, .. } = &mut self.screen {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    WorkerEvent::Done => std::process::exit(0),
                    WorkerEvent::Crashed(details) => crashed = Some(details),
                    WorkerEvent::Error(err) => error_msg = Some(err),
                    _ => {}
                }
            }
        }

        if let Some(details) = crashed {
            self.show_crash_screen(ctx, details);
            false
        } else if let Some(err) = error_msg {
            self.hidden_in_background = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            crate::log_and_show_error(&self.paths, &err);
            self.return_to_settings(ctx);
            false
        } else {
            // Пока окно скрыто в фоне во время игры, VSync отключён драйвером.
            // Ставим цикл отрисовки на паузу, чтобы не грузить ядро CPU вхолостую.
            std::thread::sleep(Duration::from_millis(250));
            ctx.request_repaint_after(Duration::from_millis(250));
            true
        }
    }
}

impl eframe::App for LauncherApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            std::process::exit(0);
        }

        if self.hidden_in_background && self.poll_background_worker(ctx) {
            return;
        }

        if !self.icons_loaded {
            self.icon_white = load_icon_texture(ctx, "launcher_icon_white", crate::ICON_WHITE_BYTES);
            self.icon_black = load_icon_texture(ctx, "launcher_icon_black", crate::ICON_BLACK_BYTES);
            self.icons_loaded = true;
        }

        self.skin_preview
            .update(ctx, self.settings.use_ely_by, &self.settings.username);

        if let Some(rx) = &self.update_check_rx {
            if let Ok(result) = rx.try_recv() {
                self.available_update = result;
                self.update_check_rx = None;
                if self.available_update.is_some() && matches!(self.screen, Screen::Settings) {
                    resize_and_center(ctx, Vec2::new(SETTINGS_SIZE.x, SETTINGS_SIZE.y + 55.0));
                }
            }
        }

        let theme = Theme::from_mode(self.theme_mode);
        theme.apply(ctx);

        self.render_custom_titlebar(ctx, &theme);

        if matches!(self.screen, Screen::Settings) {
            egui::TopBottomPanel::top("header")
                .frame(
                    egui::Frame::none()
                        .fill(theme.header)
                        .inner_margin(egui::Margin {
                            left: 24.0,
                            right: 24.0,
                            top: 8.0,
                            bottom: 16.0,
                        }),
                )
                .show(ctx, |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::BOTTOM), |ui| {
                        ui.label(
                            RichText::new("Настройки игры")
                                .size(20.0)
                                .strong()
                                .color(theme.title),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::BOTTOM), |ui| {
                            ui.label(
                                RichText::new(format!("v{CURRENT_VERSION}"))
                                    .size(12.0)
                                    .color(theme.secondary),
                            );
                        });
                    });
                });
        }

        let panel_margin = match self.screen {
            Screen::Settings => egui::Margin::same(24.0),
            Screen::Installing { .. } | Screen::Crash(_) => egui::Margin::symmetric(22.0, 16.0),
        };

        let mut settings_action = SettingsAction::None;
        let mut go_back_to_settings = false;
        let mut pending_crash: Option<CrashDetails> = None;

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme.bg).inner_margin(panel_margin))
            .show(ctx, |ui| match &mut self.screen {
                Screen::Settings => {
                    settings_action = render_settings_view(
                        ui,
                        &theme,
                        SettingsViewState {
                            paths: &self.paths,
                            settings: &mut self.settings,
                            force_update: &mut self.force_update,
                            max_system_ram: self.max_system_ram,
                            ram_rec: &mut self.ram_rec,
                            warning: self.warning.as_deref(),
                            available_update: self.available_update.clone(),
                            skin_preview: &self.skin_preview,
                        },
                    );
                }

                Screen::Installing {
                    percent,
                    status,
                    rx,
                } => {
                    let mut finished = false;
                    let mut error_msg = None;

                    while let Ok(ev) = rx.try_recv() {
                        match ev {
                            WorkerEvent::Progress(upd) => {
                                *percent = upd.percent;
                                *status = upd.status;
                            }
                            WorkerEvent::GameStarted => {
                                self.hidden_in_background = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                            }
                            WorkerEvent::Done => finished = true,
                            WorkerEvent::Crashed(details) => pending_crash = Some(details),
                            WorkerEvent::Error(err) => error_msg = Some(err),
                        }
                    }

                    ui.vertical_centered(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new(status.as_str()).size(14.5).color(theme.fg));
                        ui.add_space(12.0);
                        ui.add(
                            egui::ProgressBar::new(*percent as f32 / 100.0)
                                .desired_height(20.0)
                                .fill(theme.accent),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("{}%", *percent))
                                .size(13.0)
                                .color(theme.secondary),
                        );
                    });

                    if finished {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        std::process::exit(0);
                    } else if let Some(err) = error_msg {
                        self.hidden_in_background = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        crate::log_and_show_error(&self.paths, &err);
                        go_back_to_settings = true;
                    }
                }

                Screen::Crash(crash_state) => {
                    if matches!(
                        crash_state.render(ui, ctx, &theme, &self.paths.game),
                        CrashViewAction::BackToSettings
                    ) {
                        go_back_to_settings = true;
                    }
                }
            });

        match settings_action {
            SettingsAction::None => {}
            SettingsAction::Launch => self.start_launch(ctx),
            SettingsAction::ReinstallCore => self.reinstall_core_and_launch(ctx),
            SettingsAction::UpdateLauncher(info) => self.start_update(ctx, info),
            SettingsAction::ToggleTheme => {
                self.theme_mode = self.theme_mode.toggle();
                self.settings.theme = self.theme_mode.id().to_string();
                let _ = self.paths.save_settings(&self.settings);

                let is_dark = self.theme_mode == ThemeMode::Dark;
                #[cfg(windows)]
                crate::apply_window_icon(frame, is_dark);
            }
        }

        if let Some(details) = pending_crash {
            self.show_crash_screen(ctx, details);
        } else if go_back_to_settings {
            self.return_to_settings(ctx);
        }

        let border_painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("window_border"),
        ));
        border_painter.rect_stroke(
            ctx.screen_rect(),
            Rounding::ZERO,
            egui::Stroke::new(1.0_f32, theme.border),
        );
    }
}
