use super::skin_preview::SkinPreview;
use super::themes::{Theme, ThemeMode};
use super::widgets::{
    archive_pick_button, folder_button, theme_toggle_button, titlebar_button,
};
use crate::downloader::download_and_install_pack;
use crate::installer::{ensure_optifine, install_minecraft, ProgressUpdate};
use crate::mclogs::upload_to_mclogs;
use crate::runner::{launch_minecraft, CrashDetails, LaunchOutcome};
use crate::settings::{LauncherPaths, LauncherSettings, RamRecommendation};
use crate::updater::{check_for_update, download_and_apply_update, UpdateInfo, CURRENT_VERSION};
use eframe::egui::{self, RichText, Rounding, Vec2};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use sysinfo::System;

const SETTINGS_SIZE: Vec2 = Vec2::new(554.0, 675.0);
const PROGRESS_SIZE: Vec2 = Vec2::new(420.0, 162.0);
const CRASH_SIZE: Vec2 = Vec2::new(520.0, 390.0);
const TITLEBAR_HEIGHT: f32 = 32.0;

const JVM_PRESETS: &[(&str, &str)] = &[
    ("Стандарт", ""),
    (
        "G1GC (сборки)",
        "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=50 -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 -XX:G1HeapRegionSize=8M -XX:G1ReservePercent=20",
    ),
    (
        "Слабый ПК",
        "-XX:+UseG1GC -XX:MaxGCPauseMillis=100 -XX:+UseStringDeduplication -Dfml.readTimeout=120",
    ),
];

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

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
}

fn open_log_file(paths: &LauncherPaths) {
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
    Crash {
        details: CrashDetails,
        uploading: bool,
        upload_rx: Option<Receiver<Result<String, String>>>,
        mclogs_url: Option<String>,
        upload_error: Option<String>,
        copied: bool,
    },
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
            screen: Screen::Settings,
        }
    }

    fn return_to_settings(&mut self, ctx: &egui::Context) {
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
                    // Завершаем процесс напрямую, так как скрытое окно в Windows может не разбудить update()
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

        self.screen = Screen::Installing {
            percent: 0,
            status: "Подготовка...".to_string(),
            rx,
        };
    }
}

impl eframe::App for LauncherApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            std::process::exit(0);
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
            Screen::Installing { .. } => egui::Margin::symmetric(22.0, 16.0),
            Screen::Crash { .. } => egui::Margin::symmetric(22.0, 16.0),
        };

        let mut go_back_to_settings = false;

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme.bg).inner_margin(panel_margin))
            .show(ctx, |ui| match &mut self.screen {
                Screen::Settings => {
                    if let Some(upd) = self.available_update.clone() {
                        egui::Frame::none()
                            .fill(theme.panel)
                            .stroke(egui::Stroke::new(1.0_f32, theme.accent))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Доступна новая версия лаунчера: v{}",
                                            upd.version
                                        ))
                                        .size(13.0)
                                        .color(theme.fg),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let btn = egui::Button::new(
                                                RichText::new("Обновить")
                                                    .size(12.5)
                                                    .strong()
                                                    .color(theme.accent_text),
                                            )
                                            .fill(theme.accent)
                                            .rounding(Rounding::same(4.0));

                                            if ui.add(btn).clicked() {
                                                self.start_update(ctx, upd);
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(12.0);
                    }

                    ui.label(
                        RichText::new("ИГРОВОЙ НИК")
                            .size(11.0)
                            .strong()
                            .color(theme.secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let avatar_size = Vec2::new(34.0, 34.0);
                        let (avatar_rect, avatar_resp) =
                            ui.allocate_exact_size(avatar_size, egui::Sense::hover());

                        if ui.is_rect_visible(avatar_rect) {
                            let painter = ui.painter();
                            painter.rect_filled(avatar_rect, Rounding::same(4.0), theme.panel);
                            painter.rect_stroke(
                                avatar_rect,
                                Rounding::same(4.0),
                                egui::Stroke::new(1.0_f32, theme.border),
                            );

                            if let Some(tex) =
                                self.skin_preview.current_texture(self.settings.use_ely_by)
                            {
                                let img_rect = egui::Rect::from_center_size(
                                    avatar_rect.center(),
                                    Vec2::splat(24.0),
                                );
                                egui::Image::new(tex).paint_at(ui, img_rect);
                            }
                        }

                        let avatar_hint =
                            if self.skin_preview.is_custom_loaded(self.settings.use_ely_by) {
                                "Скин Ely.by"
                            } else {
                                "Стандартный скин"
                            };
                        avatar_resp.on_hover_text(avatar_hint);

                        let text_margin = egui::Margin::symmetric(10.0, 8.0);
                        let input_width =
                            (ui.available_width() - text_margin.sum().x).max(100.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.username)
                                .desired_width(input_width)
                                .margin(text_margin)
                                .vertical_align(egui::Align::Center)
                                .font(egui::FontId::proportional(14.0)),
                        );
                    });

                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("ССЫЛКА НА СБОРКУ ИЛИ ЛОКАЛЬНЫЙ АРХИВ")
                            .size(11.0)
                            .strong()
                            .color(theme.secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let btn_size = Vec2::new(34.0, 34.0);
                        let text_margin = egui::Margin::symmetric(10.0, 8.0);
                        let input_width =
                            (ui.available_width() - btn_size.x * 2.0 - 12.0 - text_margin.sum().x)
                                .max(100.0);

                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.build_url)
                                .desired_width(input_width)
                                .margin(text_margin)
                                .vertical_align(egui::Align::Center)
                                .font(egui::FontId::proportional(13.5)),
                        );

                        if archive_pick_button(ui, btn_size, &theme)
                            .on_hover_text("Выбрать локальный .zip / .rar архив")
                            .clicked()
                        {
                            if let Some(file) = rfd::FileDialog::new()
                                .add_filter("Архив сборки", &["zip", "rar"])
                                .pick_file()
                            {
                                self.settings.build_url = file.to_string_lossy().to_string();
                            }
                        }

                        if folder_button(ui, btn_size, &theme)
                            .on_hover_text("Открыть папку game")
                            .clicked()
                        {
                            open_folder(&self.paths.game);
                        }
                    });

                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("АРГУМЕНТЫ JAVA")
                                .size(11.0)
                                .strong()
                                .color(theme.secondary),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (label, args) in JVM_PRESETS.iter().rev() {
                                let is_active = self.settings.java_args.trim() == *args;
                                let fill = if is_active {
                                    theme.accent
                                } else {
                                    theme.panel
                                };
                                let text_col = if is_active {
                                    theme.accent_text
                                } else {
                                    theme.secondary
                                };

                                let btn = egui::Button::new(
                                    RichText::new(*label).size(10.5).color(text_col),
                                )
                                .fill(fill)
                                .stroke(egui::Stroke::new(1.0_f32, theme.border))
                                .rounding(Rounding::same(3.0))
                                .min_size(Vec2::new(0.0, 18.0));

                                if ui
                                    .add(btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.settings.java_args = (*args).to_string();
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.java_args)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(10.0, 8.0))
                            .vertical_align(egui::Align::Center)
                            .font(egui::FontId::proportional(13.5)),
                    );

                    ui.add_space(20.0);
                    egui::Frame::none()
                        .fill(theme.panel)
                        .stroke(egui::Stroke::new(1.0_f32, theme.border))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::same(16.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Оперативная память").size(14.0).strong());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("{} ГБ", self.settings.ram_gb))
                                                .size(18.0)
                                                .strong()
                                                .color(theme.accent),
                                        );
                                    },
                                );
                            });
                            ui.label(
                                RichText::new(format!(
                                    "Всего в системе: {} ГБ",
                                    self.max_system_ram
                                ))
                                .color(theme.secondary),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let rec_text = if self.ram_rec.mod_count > 0 {
                                    format!(
                                        "Рекомендуется: {} ГБ ({} мод., {:.0} МБ)",
                                        self.ram_rec.recommended_gb,
                                        self.ram_rec.mod_count,
                                        self.ram_rec.total_mb
                                    )
                                } else {
                                    format!(
                                        "Рекомендуется: {} ГБ (базовый клиент)",
                                        self.ram_rec.recommended_gb
                                    )
                                };

                                ui.label(
                                    RichText::new(rec_text)
                                        .size(11.5)
                                        .color(theme.secondary),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let is_auto = self.settings.auto_ram;
                                        let fill = if is_auto {
                                            theme.accent
                                        } else {
                                            theme.bg
                                        };
                                        let text_col = if is_auto {
                                            theme.accent_text
                                        } else {
                                            theme.secondary
                                        };

                                        let btn = egui::Button::new(
                                            RichText::new("Авто")
                                                .size(10.5)
                                                .color(text_col),
                                        )
                                        .fill(fill)
                                        .stroke(egui::Stroke::new(1.0_f32, theme.border))
                                        .rounding(Rounding::same(3.0))
                                        .min_size(Vec2::new(42.0, 18.0));

                                        let hint = if is_auto {
                                            "Автоподбор ОЗУ включён (нажмите, чтобы выбрать вручную)"
                                        } else {
                                            "Включить автоподбор ОЗУ под сборку"
                                        };

                                        if ui
                                            .add(btn)
                                            .on_hover_text(hint)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.settings.auto_ram = !self.settings.auto_ram;
                                            if self.settings.auto_ram {
                                                self.ram_rec =
                                                    self.paths.recommend_ram(self.max_system_ram);
                                                self.settings.ram_gb =
                                                    self.ram_rec.recommended_gb;
                                            }
                                            let _ = self.paths.save_settings(&self.settings);
                                        }
                                    },
                                );
                            });
                            ui.add_space(8.0);
                            ui.spacing_mut().slider_width = ui.available_width();
                            ui.add_enabled(
                                !self.settings.auto_ram,
                                egui::Slider::new(
                                    &mut self.settings.ram_gb,
                                    1..=self.max_system_ram,
                                )
                                .show_value(false),
                            );
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("1 ГБ").size(11.0).color(theme.secondary),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("{} ГБ", self.max_system_ram))
                                                .size(11.0)
                                                .color(theme.secondary),
                                        );
                                    },
                                );
                            });
                        });

                    ui.add_space(16.0);
                    ui.checkbox(&mut self.force_update, "Принудительно обновить сборку");
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.settings.no_gui,
                        "При следующем запуске пропустить GUI",
                    );
                    ui.add_space(6.0);
                    ui.checkbox(&mut self.settings.use_ely_by, "Система скинов Ely.by");

                    if let Some(warn) = &self.warning {
                        ui.add_space(10.0);
                        ui.label(RichText::new(warn).color(theme.warning));
                    }

                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), 42.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                if theme_toggle_button(ui, Vec2::new(42.0, 42.0), &theme).clicked()
                                {
                                    self.theme_mode = self.theme_mode.toggle();
                                    self.settings.theme = self.theme_mode.id().to_string();
                                    let _ = self.paths.save_settings(&self.settings);

                                    let is_dark = self.theme_mode == ThemeMode::Dark;
                                    #[cfg(windows)]
                                    crate::apply_window_icon(frame, is_dark);
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let btn_resp = ui
                                            .allocate_ui_with_layout(
                                                Vec2::new(162.0, 42.0),
                                                egui::Layout::centered_and_justified(
                                                    egui::Direction::LeftToRight,
                                                ),
                                                |ui| {
                                                    let btn = egui::Button::new(
                                                        RichText::new("Запустить")
                                                            .size(14.5)
                                                            .strong()
                                                            .color(theme.accent_text),
                                                    )
                                                    .fill(theme.accent)
                                                    .rounding(Rounding::same(4.0));
                                                    ui.add(btn)
                                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                },
                                            )
                                            .inner;

                                        let trigger_launch = btn_resp.clicked()
                                            || ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let mut trigger_reinstall_core = false;

                                        btn_resp.context_menu(|ui| {
                                            ui.set_min_width(210.0);
                                            if ui
                                                .button("Переустановить Forge и библиотеки")
                                                .clicked()
                                            {
                                                trigger_reinstall_core = true;
                                                ui.close_menu();
                                            }
                                            if ui.button("Открыть лог лаунчера").clicked() {
                                                open_log_file(&self.paths);
                                                ui.close_menu();
                                            }
                                        });

                                        if trigger_reinstall_core {
                                            self.reinstall_core_and_launch(ctx);
                                        } else if trigger_launch {
                                            self.start_launch(ctx);
                                        }
                                    },
                                );
                            },
                        );
                    });
                }

                Screen::Installing {
                    percent,
                    status,
                    rx,
                } => {
                    let mut finished = false;
                    let mut crashed_details: Option<CrashDetails> = None;
                    let mut error_msg = None;

                    while let Ok(ev) = rx.try_recv() {
                        match ev {
                            WorkerEvent::Progress(upd) => {
                                *percent = upd.percent;
                                *status = upd.status;
                            }
                            WorkerEvent::GameStarted => {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                            }
                            WorkerEvent::Done => finished = true,
                            WorkerEvent::Crashed(details) => crashed_details = Some(details),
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
                    } else if let Some(details) = crashed_details {
                        let _ = crate::append_error_log(&self.paths, &details.summary);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        resize_and_center(ctx, CRASH_SIZE);

                        self.screen = Screen::Crash {
                            details,
                            uploading: false,
                            upload_rx: None,
                            mclogs_url: None,
                            upload_error: None,
                            copied: false,
                        };
                    } else if let Some(err) = error_msg {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        crate::log_and_show_error(&self.paths, &err);
                        go_back_to_settings = true;
                    }
                }

                Screen::Crash {
                    details,
                    uploading,
                    upload_rx,
                    mclogs_url,
                    upload_error,
                    copied,
                } => {
                    if let Some(rx) = upload_rx {
                        if let Ok(res) = rx.try_recv() {
                            *uploading = false;
                            *upload_rx = None;
                            match res {
                                Ok(url) => {
                                    *mclogs_url = Some(url);
                                    *upload_error = None;
                                }
                                Err(err) => {
                                    *upload_error = Some(err);
                                }
                            }
                        }
                    }

                    ui.label(
                        RichText::new("Сбой запуска Minecraft")
                            .size(18.0)
                            .strong()
                            .color(theme.warning),
                    );
                    ui.add_space(8.0);

                    egui::Frame::none()
                        .fill(theme.panel)
                        .stroke(egui::Stroke::new(1.0_f32, theme.border))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::same(12.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .max_height(155.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&details.summary)
                                            .size(13.0)
                                            .color(theme.fg),
                                    );
                                    if let Some(path) = &details.report_path {
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(format!("Файл: {}", path.display()))
                                                .size(11.5)
                                                .color(theme.secondary),
                                        );
                                    }
                                });
                        });

                    ui.add_space(12.0);

                    egui::Frame::none()
                        .fill(theme.panel)
                        .stroke(egui::Stroke::new(1.0_f32, theme.border))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            if *uploading {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("Загрузка полного лога на MCLogs...")
                                            .size(13.0)
                                            .color(theme.fg),
                                    );
                                });
                            } else if let Some(url) = mclogs_url {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("MCLogs:")
                                            .size(12.5)
                                            .strong()
                                            .color(theme.secondary),
                                    );
                                    ui.hyperlink_to(
                                        RichText::new(url.as_str())
                                            .size(13.0)
                                            .color(theme.accent),
                                        url.as_str(),
                                    );

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let copy_label = if *copied {
                                                "Скопировано"
                                            } else {
                                                "Копировать"
                                            };
                                            let copy_btn = egui::Button::new(
                                                RichText::new(copy_label)
                                                    .size(12.0)
                                                    .color(theme.accent_text),
                                            )
                                            .fill(theme.accent)
                                            .rounding(Rounding::same(4.0));

                                            if ui
                                                .add(copy_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                ctx.copy_text(url.clone());
                                                *copied = true;
                                            }
                                        },
                                    );
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Нужно скинуть лог другу или в поддержку?")
                                            .size(12.5)
                                            .color(theme.secondary),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let upload_btn = egui::Button::new(
                                                RichText::new("Загрузить на MCLogs")
                                                    .size(12.5)
                                                    .strong()
                                                    .color(theme.accent_text),
                                            )
                                            .fill(theme.accent)
                                            .rounding(Rounding::same(4.0));

                                            if ui
                                                .add(upload_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                *uploading = true;
                                                *upload_error = None;
                                                *copied = false;

                                                let (tx, rx) = mpsc::channel();
                                                let log_to_send = details.full_log.clone();
                                                let ctx_clone = ctx.clone();
                                                std::thread::spawn(move || {
                                                    let res = upload_to_mclogs(&log_to_send)
                                                        .map_err(|e| format!("{e:#}"));
                                                    let _ = tx.send(res);
                                                    ctx_clone.request_repaint();
                                                });
                                                *upload_rx = Some(rx);
                                            }
                                        },
                                    );
                                });
                            }

                            if let Some(err) = upload_error {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(err.as_str())
                                        .size(12.0)
                                        .color(theme.warning),
                                );
                            }
                        });

                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.horizontal(|ui| {
                            let folder_btn = egui::Button::new(
                                RichText::new("Открыть папку game")
                                    .size(12.5)
                                    .color(theme.fg),
                            )
                            .fill(theme.panel)
                            .stroke(egui::Stroke::new(1.0_f32, theme.border))
                            .rounding(Rounding::same(4.0))
                            .min_size(Vec2::new(0.0, 34.0));

                            if ui
                                .add(folder_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                open_folder(&self.paths.game);
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let back_btn = egui::Button::new(
                                        RichText::new("В настройки")
                                            .size(13.0)
                                            .strong()
                                            .color(theme.fg),
                                    )
                                    .fill(theme.panel)
                                    .stroke(egui::Stroke::new(1.0_f32, theme.border))
                                    .rounding(Rounding::same(4.0))
                                    .min_size(Vec2::new(124.0, 34.0));

                                    if ui
                                        .add(back_btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        go_back_to_settings = true;
                                    }
                                },
                            );
                        });
                    });
                }
            });

        if go_back_to_settings {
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
