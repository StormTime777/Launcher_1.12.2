use eframe::egui::{self, Color32};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn id(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    pub fn from_id(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => Self::system(),
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }

    #[cfg(windows)]
    pub fn system() -> Self {
        use std::ffi::c_void;

        const HKEY_CURRENT_USER: isize = 0x80000001u32 as i32 as isize;
        const RRF_RT_REG_DWORD: u32 = 0x00000010;

        #[link(name = "advapi32")]
        extern "system" {
            fn RegGetValueW(
                hkey: isize,
                lpsubkey: *const u16,
                lpvalue: *const u16,
                dwflags: u32,
                pdwtype: *mut u32,
                pvdata: *mut c_void,
                pcbdata: *mut u32,
            ) -> i32;
        }

        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();

        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;

        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            )
        };

        if status == 0 && data == 1 {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        }
    }

    #[cfg(not(windows))]
    pub fn system() -> Self {
        ThemeMode::Dark
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub is_dark: bool,
    pub bg: Color32,
    pub header: Color32,
    pub panel: Color32,
    pub widget_bg: Color32,
    pub field: Color32,
    pub fg: Color32,
    pub title: Color32,
    pub secondary: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub warning: Color32,
}

impl Theme {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            // Чёрный + красный
            ThemeMode::Dark => Self {
                is_dark: true,
                bg: Color32::from_rgb(18, 18, 20),
                header: Color32::from_rgb(24, 24, 28),
                panel: Color32::from_rgb(28, 28, 33),
                widget_bg: Color32::from_rgb(54, 54, 62),
                field: Color32::from_rgb(15, 15, 18),
                fg: Color32::from_rgb(240, 240, 244),
                title: Color32::from_rgb(180, 180, 190),
                secondary: Color32::from_rgb(145, 145, 156),
                accent: Color32::from_rgb(225, 45, 55),
                accent_text: Color32::WHITE,
                hover: Color32::from_rgb(44, 36, 40),
                border: Color32::from_rgb(48, 48, 56),
                warning: Color32::from_rgb(255, 110, 110),
            },
            // Белый + голубой
            ThemeMode::Light => Self {
                is_dark: false,
                bg: Color32::from_rgb(245, 246, 248),
                header: Color32::from_rgb(245, 246, 248),
                panel: Color32::from_rgb(255, 255, 255),
                widget_bg: Color32::from_rgb(222, 226, 232),
                field: Color32::from_rgb(255, 255, 255),
                fg: Color32::from_rgb(28, 31, 36),
                title: Color32::from_rgb(42, 48, 58),
                secondary: Color32::from_rgb(108, 115, 126),
                accent: Color32::from_rgb(20, 135, 230),
                accent_text: Color32::WHITE,
                hover: Color32::from_rgb(232, 239, 248),
                border: Color32::from_rgb(216, 220, 228),
                warning: Color32::from_rgb(215, 55, 55),
            },
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.is_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };

        visuals.panel_fill = self.bg;
        visuals.window_fill = self.panel;
        visuals.extreme_bg_color = self.field;
        visuals.override_text_color = Some(self.fg);
        visuals.selection.bg_fill = self.accent;
        visuals.selection.stroke = egui::Stroke::new(1.0_f32, self.accent_text);

        visuals.widgets.inactive.bg_fill = self.widget_bg;
        visuals.widgets.inactive.weak_bg_fill = self.panel;
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, self.border);

        visuals.widgets.hovered.bg_fill = self.hover;
        visuals.widgets.hovered.weak_bg_fill = self.hover;
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, self.accent);

        visuals.widgets.active.bg_fill = self.accent;
        visuals.widgets.active.weak_bg_fill = self.accent;
        visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, self.accent);

        ctx.set_visuals(visuals);
    }
}