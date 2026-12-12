use crate::downloader::download_and_install_pack;
use crate::installer::{ensure_optifine, install_minecraft, ProgressUpdate};
use crate::runner::launch_minecraft;
use crate::settings::{LauncherPaths, LauncherSettings, RamRecommendation};
use crate::ui_themes::{Theme, ThemeMode};
use crate::updater::{check_for_update, download_and_apply_update, UpdateInfo, CURRENT_VERSION};
use eframe::egui::{self, Color32, RichText, Rounding, Vec2};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sysinfo::System;

const SETTINGS_SIZE: Vec2 = Vec2::new(554.0, 675.0);
const PROGRESS_SIZE: Vec2 = Vec2::new(420.0, 162.0);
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

fn create_steve_head_image() -> egui::ColorImage {
    let skin = Color32::from_rgb(183, 130, 100);
    let hair = Color32::from_rgb(47, 32, 19);
    let eye_w = Color32::from_rgb(255, 255, 255);
    let eye_b = Color32::from_rgb(65, 55, 135);
    let nose = Color32::from_rgb(148, 96, 72);
    let mouth = Color32::from_rgb(112, 66, 52);

    let pixels = [
        hair, hair, hair, hair, hair, hair, hair, hair,
        hair, hair, hair, hair, hair, hair, hair, hair,
        hair, skin, skin, skin, skin, skin, skin, hair,
        skin, skin, skin, skin, skin, skin, skin, skin,
        skin, eye_w, eye_b, skin, skin, eye_b, eye_w, skin,
        skin, skin, skin, nose, nose, skin, skin, skin,
        skin, skin, mouth, skin, skin, mouth, skin, skin,
        skin, skin, mouth, mouth, mouth, mouth, skin, skin,
    ];
    egui::ColorImage {
        size: [8, 8],
        pixels: pixels.to_vec(),
    }
}

fn fetch_ely_head_image(username: &str) -> Option<egui::ColorImage> {
    let url = format!("https://skinsystem.ely.by/skins/{}.png", username.trim());
    let rt = tokio::runtime::Runtime::new().ok()?;
    let bytes = rt.block_on(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
            .ok()?;
        let resp = client.get(&url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.bytes().await.ok()
    })?;

    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    if img.width() < 64 || img.height() < 32 {
        return None;
    }

    let mut out = Vec::with_capacity(64);
    for y in 0..8u32 {
        for x in 0..8u32 {
            let base = img.get_pixel(8 + x, 8 + y).0;
            let hat = img.get_pixel(40 + x, 8 + y).0;
            let a = hat[3] as u32;
            let inv = 255 - a;
            let r = ((hat[0] as u32 * a + base[0] as u32 * inv) / 255) as u8;
            let g = ((hat[1] as u32 * a + base[1] as u32 * inv) / 255) as u8;
            let b = ((hat[2] as u32 * a + base[2] as u32 * inv) / 255) as u8;
            out.push(Color32::from_rgba_unmultiplied(r, g, b, 255));
        }
    }

    Some(egui::ColorImage {
        size: [8, 8],
        pixels: out,
    })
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

fn archive_pick_button(ui: &mut egui::Ui, size: Vec2, theme: &Theme) -> egui::Response {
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
        let box_rect = egui::Rect::from_center_size(c, Vec2::new(14.0, 13.0));
        painter.rect_stroke(
            box_rect,
            Rounding::same(2.0),
            egui::Stroke::new(1.4_f32, icon_color),
        );
        painter.line_segment(
            [egui::Pos2::new(c.x - 7.0, c.y - 2.0), egui::Pos2::new(c.x + 7.0, c.y - 2.0)],
            egui::Stroke::new(1.2_f32, icon_color),
        );
        painter.rect_filled(
            egui::Rect::from_center_size(egui::Pos2::new(c.x, c.y + 2.0), Vec2::new(3.0, 4.0)),
            Rounding::ZERO,
            icon_color,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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

struct HeadFetchResult {
    query_key: String,
    image: Option<egui::ColorImage>,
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
    steve_head_tex: Option<egui::TextureHandle>,
    custom_head_tex: Option<egui::TextureHandle>,
    last_head_query: String,
    pending_head_query: Option<(String, Instant)>,
    head_rx: Option<Receiver<HeadFetchResult>>,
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

        let initial_query = if settings.use_ely_by {
            settings.username.trim().to_string()
        } else {
            String::new()
        };

        let pending_head_query = if !initial_query.is_empty() {
            Some((initial_query.clone(), Instant::now() - Duration::from_secs(1)))
        } else {
            None
        };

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
            steve_head_tex: None,
            custom_head_tex: None,
            last_head_query: initial_query,
            pending_head_query,
            head_rx: None,
            screen: Screen::Settings,
        }
    }

    fn update_skin_head(&mut self, ctx: &egui::Context) {
        if self.steve_head_tex.is_none() {
            self.steve_head_tex = Some(ctx.load_texture(
                "steve_head",
                create_steve_head_image(),
                egui::TextureOptions::NEAREST,
            ));
        }

        if let Some(rx) = &self.head_rx {
            if let Ok(res) = rx.try_recv() {
                self.head_rx = None;
                let current_key = if self.settings.use_ely_by {
                    self.settings.username.trim()
                } else {
                    ""
                };
                if res.query_key.eq_ignore_ascii_case(current_key) {
                    self.custom_head_tex = res.image.map(|img| {
                        ctx.load_texture("ely_head", img, egui::TextureOptions::NEAREST)
                    });
                }
            }
        }

        let desired_key = if self.settings.use_ely_by {
            self.settings.username.trim().to_string()
        } else {
            String::new()
        };

        if !desired_key.eq_ignore_ascii_case(&self.last_head_query) {
            self.last_head_query = desired_key.clone();
            if desired_key.is_empty() {
                self.custom_head_tex = None;
                self.pending_head_query = None;
            } else {
                self.pending_head_query = Some((desired_key, Instant::now()));
            }
        }

        if let Some((query, changed_at)) = &self.pending_head_query {
            let elapsed = changed_at.elapsed();
            if elapsed >= Duration::from_millis(450) {
                let q = query.clone();
                self.pending_head_query = None;
                let (tx, rx) = mpsc::channel::<HeadFetchResult>();
                let ctx_clone = ctx.clone();
                std::thread::spawn(move || {
                    let image = fetch_ely_head_image(&q);
                    let _ = tx.send(HeadFetchResult {
                        query_key: q,
                        image,
                    });
                    ctx_clone.request_repaint();
                });
                self.head_rx = Some(rx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(450) - elapsed);
            }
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

        self.update_skin_head(ctx);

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

                            let tex = if self.settings.use_ely_by {
                                self.custom_head_tex
                                    .as_ref()
                                    .or(self.steve_head_tex.as_ref())
                            } else {
                                self.steve_head_tex.as_ref()
                            };

                            if let Some(tex) = tex {
                                let img_rect = egui::Rect::from_center_size(
                                    avatar_rect.center(),
                                    Vec2::splat(24.0),
                                );
                                egui::Image::new(tex).paint_at(ui, img_rect);
                            }
                        }

                        let avatar_hint = if self.settings.use_ely_by && self.custom_head_tex.is_some()
                        {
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
                                .hint_text("Ссылка или путь к .zip / .rar файлу")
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
                        self.ram_rec = self.paths.recommend_ram(self.max_system_ram);
                        if let Ok(saved) = self.paths.load_settings() {
                            self.settings.ram_gb = saved.ram_gb.clamp(1, self.max_system_ram);
                            self.settings.auto_ram = saved.auto_ram;
                        }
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
