use super::themes::Theme;
use eframe::egui::{self, Color32, Rounding, Vec2};

pub fn titlebar_button(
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

pub fn archive_pick_button(ui: &mut egui::Ui, size: Vec2, theme: &Theme) -> egui::Response {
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

pub fn folder_button(ui: &mut egui::Ui, size: Vec2, theme: &Theme) -> egui::Response {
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

pub fn theme_toggle_button(ui: &mut egui::Ui, size: Vec2, theme: &Theme) -> egui::Response {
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
