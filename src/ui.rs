use crate::downloader::download_and_install_pack;
use crate::installer::{ensure_optifine, install_minecraft, ProgressUpdate};
use crate::runner::launch_minecraft;
use crate::settings::{LauncherPaths, LauncherSettings};
use crate::ui_themes::{Theme, ThemeMode};
use crate::updater::{check_for_update, download_and_apply_update, UpdateInfo, CURRENT_VERSION};
use eframe::egui::{self, Color32, RichText, Rounding, Vec2};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use sysinfo::System;

const SETTINGS_SIZE: Vec2 = Vec2::new(554.0, 647.0);
const PROGRESS_SIZE: Vec2 = Vec2::new(420.0, 162.0);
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

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
}

fn titlebar_button(
    ui: &mut egui::Ui,
    size: Vec2,
    theme: &Theme,
    is_close: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if is_close {
            if response.is_pointer_button_down_on() {
                Color32::from_rgb(190, 20, 35)
            } else if response.hovered() {
                Color32::from_rgb(232, 17, 35)
            } else {
                Color32::TRANSPARENT
            }
        } else if response.is_pointer_button_down_on() {
            theme.accent
        } else if response.hovered() {
            theme.hover
        } else {
            Color32::TRANSPARENT
        };

        let fg = if is_close && (response.hovered() || response.is_pointer_button_down_on()) {
            Color32::WHITE
        } else if !is_close && response.is_pointer_button_down_on() {
            theme.accent_text
        } else if response.hovered() {
            theme.fg
        } else {
            theme.secondary
        };

        let painter = ui.painter();
        if bg != Color32::TRANSPARENT {
            painter.rect_filled(rect, Rounding::ZERO, bg);
        }

        let c = rect.center();
        let stroke = egui::Stroke::new(1.2_f32, fg);
        if is_close {
            let d = 4.5;
            painter.line_segment(
                [egui::Pos2::new(c.x - d, c.y - d), egui::Pos2::new(c.x + d, c.y + d)],
                stroke,
            );
            painter.line_segment(
                [egui::Pos2::new(c.x + d, c.y - d), egui::Pos2::new(c.x - d, c.y + d)],
                stroke,
            );
        } else {
            painter.line_segment(
                [egui::Pos2::new(c.x - 5.0, c.y), egui::Pos2::new(c.x + 5.0, c.y)],
                stroke,
            );
        }
    }
    response
}

fn folder_button(ui: &mut egui::Ui, size: Vec2, theme: &Theme) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if response.is_pointer_button_down_on() {
            theme.accent
        } else if response.hovered() {
            theme.hover
        } else {
            theme.panel
        };

        let icon_color = if response.is_pointer_button_down_on() {
            theme.accent_text
        } else if response.hovered() {
            theme.fg
        } else {
            theme.secondary
        };

        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(4.0), bg);
        painter.rect_stroke(
            rect,
            Rounding::same(4.0),
            egui::Stroke::new(1.0_f32, theme.border),
        );

        let c = rect.center();
        let tab = egui::Rect::from_min_max(
            egui::Pos2::new(c.x - 8.0, c.y - 6.5),
            egui::Pos2::new(c.x - 1.0, c.y - 3.0),
        );
        let body = egui::Rect::from_min_max(
            egui::Pos2::new(c.x - 8.0, c.y - 4.0),
            egui::Pos2::new(c.x + 8.0, c.y + 6.5),
        );
        painter.rect_filled(
            tab,
            Rounding {
                nw: 2.0,
                ne: 2.0,
                sw: 0.0,
                se: 0.0,
            },
            icon_color,
        );
        painter.rect_filled(body, Rounding::same(2.0), icon_color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn theme_toggle_button(ui: &mut egui::Ui, size: Vec2, theme: &Theme) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if response.is_pointer_button_down_on() {
            theme.accent
        } else if response.hovered() {
            theme.hover
        } else {
            theme.panel
        };

        let icon_color = if response.is_pointer_button_down_on() {
            theme.accent_text
        } else if response.hovered() {
            theme.fg
        } else {
            theme.secondary
        };

        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(4.0), bg);
        painter.rect_stroke(
            rect,
            Rounding::same(4.0),
            egui::Stroke::new(1.0_f32, theme.border),
        );

        let c = rect.center();
        if theme.is_dark {
            painter.circle_filled(c, 4.2, icon_color);
            let stroke = egui::Stroke::new(1.5_f32, icon_color);
            for i in 0..8 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = Vec2::new(angle.cos(), angle.sin());
                painter.line_segment([c + dir * 6.8, c + dir * 9.2], stroke);
            }
        } else {
            painter.circle_filled(c, 7.0, icon_color);
            painter.circle_filled(c + Vec2::new(3.2, -2.2), 6.0, bg);
        }
    }
    let hint = if theme.is_dark {
        "Переключить на светлую тему"
    } else {
        "Переключить на тёмную тему"
    };
    response
        .on_hover_text(hint)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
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
    Done,
    Error(String),
}

enum Screen {
    Settings,
    Installing {
        percent: u8,
        status: String,
        rx: Receiver<WorkerEvent>,
    },
}

pub struct LauncherApp {
    paths: LauncherPaths,
    settings: LauncherSettings,
    theme_mode: ThemeMode,
    force_update: bool,
    max_system_ram: u32,
    warning: Option<String>,
    available_update: Option<UpdateInfo>,
    update_check_rx: Option<Receiver<Option<UpdateInfo>>>,
    icon_white: Option<egui::TextureHandle>,
    icon_black: Option<egui::TextureHandle>,
    icons_loaded: bool,
    screen: Screen,
}

impl LauncherApp {
    pub fn new(paths: LauncherPaths, settings: LauncherSettings) -> Self {
        let mut sys = System::new();
        sys.refresh_memory();
        let total_gb = ((sys.total_memory() / (1024 * 1024 * 1024)) as u32).clamp(1, 32);

        let mut settings = settings;
        settings.ram_gb = settings.ram_gb.clamp(1, total_gb);
        let theme_mode = ThemeMode::from_id(&settings.theme);

        let (upd_tx, upd_rx) = mpsc::channel::<Option<UpdateInfo>>();
        std::thread::spawn(move || {
            let found = tokio::runtime::Runtime::new()
                .ok()
                .and_then(|rt| rt.block_on(check_for_update()).ok().flatten());
            let _ = upd_tx.send(found);
        });

        Self {
            paths,
            settings,
            theme_mode,
            force_update: false,
            max_system_ram: total_gb,
            warning: None,
            available_update: None,
            update_check_rx: Some(upd_rx),
            icon_white: None,
            icon_black: None,
            icons_loaded: false,
            screen: Screen::Settings,
        }
    }

    fn render_custom_titlebar(&self, ctx: &egui::Context, theme: &Theme) {
        egui::TopBottomPanel::top("custom_titlebar")
            .exact_height(TITLEBAR_HEIGHT)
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

                ui.allocate_ui_at_rect(bar_rect, |ui| {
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

                        ui.label(
                            RichText::new("Launcher")
                                .size(12.5)
                                .color(theme.title),
                        );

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

    fn start_launch(&mut self, ctx: &egui::Context) {
        self.settings.username = self.settings.username.trim().to_string();
        self.settings.build_url = self.settings.build_url.trim().to_string();
        self.settings.java_args = self.settings.java_args.trim().to_string();
        self.settings.theme = self.theme_mode.id().to_string();

        if self.settings.username.is_empty() {
            self.warning = Some("Введи игровой ник.".to_string());
            return;
        }
        self.warning = None;

        if let Err(e) = self.paths.save_settings(&self.settings) {
            self.warning = Some(format!("Ошибка сохранения настроек: {e}"));
            return;
        }

        let (tx, rx) = mpsc::channel::<WorkerEvent>();
        let paths = self.paths.clone();
        let mut settings = self.settings.clone();
        let force_update = self.force_update;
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
                    paths.save_settings(&settings)?;
                }

                ensure_optifine(&paths, Some(cb)).await?;

                launch_minecraft(
                    &paths,
                    &settings.username,
                    settings.ram_gb,
                    &settings.java_args,
                    settings.use_ely_by,
                )?;
                anyhow::Ok(())
            });

            match result {
                Ok(()) => {
                    let _ = tx.send(WorkerEvent::Done);
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(format!("{e:?}")));
                }
            }
            ctx_clone.request_repaint();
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
        if !self.icons_loaded {
            self.icon_white = load_icon_texture(ctx, "launcher_icon_white", crate::ICON_WHITE_BYTES);
            self.icon_black = load_icon_texture(ctx, "launcher_icon_black", crate::ICON_BLACK_BYTES);
            self.icons_loaded = true;
        }

        if let Some(rx) = &self.update_check_rx {
            if let Ok(result) = rx.try_recv() {
                self.available_update = result;
                self.update_check_rx = None;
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

        let panel_margin = if matches!(self.screen, Screen::Settings) {
            egui::Margin::same(24.0)
        } else {
            egui::Margin::symmetric(22.0, 16.0)
        };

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
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.username)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(10.0, 8.0))
                            .vertical_align(egui::Align::Center)
                            .font(egui::FontId::proportional(14.0)),
                    );

                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("ССЫЛКА НА СБОРКУ")
                            .size(11.0)
                            .strong()
                            .color(theme.secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let btn_size = Vec2::new(34.0, 34.0);
                        let text_margin = egui::Margin::symmetric(10.0, 8.0);
                        let input_width =
                            (ui.available_width() - btn_size.x - 8.0 - text_margin.sum().x)
                                .max(100.0);

                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.build_url)
                                .desired_width(input_width)
                                .margin(text_margin)
                                .vertical_align(egui::Align::Center)
                                .font(egui::FontId::proportional(13.5)),
                        );

                        if folder_button(ui, btn_size, &theme)
                            .on_hover_text("Открыть папку game")
                            .clicked()
                        {
                            open_folder(&self.paths.game);
                        }
                    });

                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("АРГУМЕНТЫ JAVA")
                            .size(11.0)
                            .strong()
                            .color(theme.secondary),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.java_args)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(10.0, 8.0))
                            .vertical_align(egui::Align::Center)
                            .hint_text("Например: -XX:+UseG1GC -XX:+UnlockExperimentalVMOptions")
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
                            ui.add_space(8.0);
                            ui.spacing_mut().slider_width = ui.available_width();
                            ui.add(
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
                                        let clicked = ui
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
                                                    ui.add(btn).clicked()
                                                },
                                            )
                                            .inner;

                                        if clicked || ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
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
                    let mut error_msg = None;

                    while let Ok(ev) = rx.try_recv() {
                        match ev {
                            WorkerEvent::Progress(upd) => {
                                *percent = upd.percent;
                                *status = upd.status;
                            }
                            WorkerEvent::Done => finished = true,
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
                    } else if let Some(err) = error_msg {
                        crate::log_and_show_error(&self.paths, &err);
                        resize_and_center(ctx, SETTINGS_SIZE);
                        self.screen = Screen::Settings;
                    }
                }
            });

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
