use super::app::{open_folder, open_log_file};
use super::skin_preview::SkinPreview;
use super::themes::Theme;
use super::widgets::{archive_pick_button, folder_button, theme_toggle_button};
use crate::settings::{LauncherPaths, LauncherSettings, RamRecommendation};
use crate::updater::UpdateInfo;
use eframe::egui::{self, RichText, Rounding, Vec2};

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

pub enum SettingsAction {
    None,
    Launch,
    ReinstallCore,
    UpdateLauncher(UpdateInfo),
    ToggleTheme,
}

pub struct SettingsViewState<'a> {
    pub paths: &'a LauncherPaths,
    pub settings: &'a mut LauncherSettings,
    pub force_update: &'a mut bool,
    pub max_system_ram: u32,
    pub ram_rec: &'a mut RamRecommendation,
    pub warning: Option<&'a str>,
    pub available_update: Option<UpdateInfo>,
    pub skin_preview: &'a SkinPreview,
}

pub fn render_settings_view(
    ui: &mut egui::Ui,
    theme: &Theme,
    state: SettingsViewState<'_>,
) -> SettingsAction {
    let mut action = SettingsAction::None;

    if let Some(upd) = state.available_update {
        let upd_for_btn = upd.clone();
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
                                action = SettingsAction::UpdateLauncher(upd_for_btn);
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

            if let Some(tex) = state
                .skin_preview
                .current_texture(state.settings.use_ely_by)
            {
                let img_rect =
                    egui::Rect::from_center_size(avatar_rect.center(), Vec2::splat(24.0));
                egui::Image::new(tex).paint_at(ui, img_rect);
            }
        }

        let avatar_hint = if state
            .skin_preview
            .is_custom_loaded(state.settings.use_ely_by)
        {
            "Скин Ely.by"
        } else {
            "Стандартный скин"
        };
        avatar_resp.on_hover_text(avatar_hint);

        let text_margin = egui::Margin::symmetric(10.0, 8.0);
        let input_width = (ui.available_width() - text_margin.sum().x).max(100.0);
        ui.add(
            egui::TextEdit::singleline(&mut state.settings.username)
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
            (ui.available_width() - btn_size.x * 2.0 - 12.0 - text_margin.sum().x).max(100.0);

        ui.add(
            egui::TextEdit::singleline(&mut state.settings.build_url)
                .desired_width(input_width)
                .margin(text_margin)
                .vertical_align(egui::Align::Center)
                .hint_text("Ссылка или путь к .zip / .rar файлу")
                .font(egui::FontId::proportional(13.5)),
        );

        if archive_pick_button(ui, btn_size, theme)
            .on_hover_text("Выбрать локальный .zip / .rar архив")
            .clicked()
        {
            if let Some(file) = rfd::FileDialog::new()
                .add_filter("Архив сборки", &["zip", "rar"])
                .pick_file()
            {
                state.settings.build_url = file.to_string_lossy().to_string();
            }
        }

        if folder_button(ui, btn_size, theme)
            .on_hover_text("Открыть папку game")
            .clicked()
        {
            open_folder(&state.paths.game);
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
                let is_active = state.settings.java_args.trim() == *args;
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

                let btn = egui::Button::new(RichText::new(*label).size(10.5).color(text_col))
                    .fill(fill)
                    .stroke(egui::Stroke::new(1.0_f32, theme.border))
                    .rounding(Rounding::same(3.0))
                    .min_size(Vec2::new(0.0, 18.0));

                if ui
                    .add(btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    state.settings.java_args = (*args).to_string();
                }
            }
        });
    });
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::singleline(&mut state.settings.java_args)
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
                            RichText::new(format!("{} ГБ", state.settings.ram_gb))
                                .size(18.0)
                                .strong()
                                .color(theme.accent),
                        );
                    },
                );
            });
            ui.label(
                RichText::new(format!("Всего в системе: {} ГБ", state.max_system_ram))
                    .color(theme.secondary),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let rec_text = if state.ram_rec.mod_count > 0 {
                    format!(
                        "Рекомендуется: {} ГБ ({} мод., {:.0} МБ)",
                        state.ram_rec.recommended_gb,
                        state.ram_rec.mod_count,
                        state.ram_rec.total_mb
                    )
                } else {
                    format!(
                        "Рекомендуется: {} ГБ (базовый клиент)",
                        state.ram_rec.recommended_gb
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
                        let is_auto = state.settings.auto_ram;
                        let fill = if is_auto { theme.accent } else { theme.bg };
                        let text_col = if is_auto {
                            theme.accent_text
                        } else {
                            theme.secondary
                        };

                        let btn = egui::Button::new(
                            RichText::new("Авто").size(10.5).color(text_col),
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
                            state.settings.auto_ram = !state.settings.auto_ram;
                            if state.settings.auto_ram {
                                *state.ram_rec = state.paths.recommend_ram(state.max_system_ram);
                                state.settings.ram_gb = state.ram_rec.recommended_gb;
                            }
                            let _ = state.paths.save_settings(state.settings);
                        }
                    },
                );
            });
            ui.add_space(8.0);
            ui.spacing_mut().slider_width = ui.available_width();
            ui.add_enabled(
                !state.settings.auto_ram,
                egui::Slider::new(&mut state.settings.ram_gb, 1..=state.max_system_ram)
                    .show_value(false),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("1 ГБ").size(11.0).color(theme.secondary));
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.label(
                            RichText::new(format!("{} ГБ", state.max_system_ram))
                                .size(11.0)
                                .color(theme.secondary),
                        );
                    },
                );
            });
        });

    ui.add_space(16.0);
    ui.checkbox(state.force_update, "Принудительно обновить сборку");
    ui.add_space(6.0);
    ui.checkbox(
        &mut state.settings.no_gui,
        "При следующем запуске пропустить GUI",
    );
    ui.add_space(6.0);
    ui.checkbox(&mut state.settings.use_ely_by, "Система скинов Ely.by");

    if let Some(warn) = state.warning {
        ui.add_space(10.0);
        ui.label(RichText::new(warn).color(theme.warning));
    }

    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 42.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if theme_toggle_button(ui, Vec2::new(42.0, 42.0), theme).clicked() {
                    action = SettingsAction::ToggleTheme;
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

                        let trigger_launch =
                            btn_resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter));

                        btn_resp.context_menu(|ui| {
                            ui.set_min_width(210.0);
                            if ui
                                .button("Переустановить Forge и библиотеки")
                                .clicked()
                            {
                                action = SettingsAction::ReinstallCore;
                                ui.close_menu();
                            }
                            if ui.button("Открыть лог лаунчера").clicked() {
                                open_log_file(state.paths);
                                ui.close_menu();
                            }
                        });

                        if matches!(action, SettingsAction::None) && trigger_launch {
                            action = SettingsAction::Launch;
                        }
                    },
                );
            },
        );
    });

    action
}
