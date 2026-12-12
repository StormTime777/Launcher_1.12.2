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
            ThemeMode::Dark => Self {
                is_dark: true,
                bg: Color32::from_rgb(30, 30, 34),
                header: Color32::from_rgb(35, 35, 40),
                panel: Color32::from_rgb(39, 39, 44),
                widget_bg: Color32::from_rgb(60, 60, 68),
                field: Color32::from_rgb(27, 27, 31),
                fg: Color32::from_rgb(235, 235, 240),
                title: Color32::from_rgb(150, 150, 160),
                secondary: Color32::from_rgb(155, 155, 165),
                accent: Color32::from_rgb(125, 95, 220),
                accent_text: Color32::WHITE,
                hover: Color32::from_rgb(52, 52, 60),
                border: Color32::from_rgb(58, 58, 66),
                warning: Color32::from_rgb(240, 120, 120),
            },
            ThemeMode::Light => Self {
                is_dark: false,
                bg: Color32::from_rgb(242, 243, 247),
                header: Color32::from_rgb(232, 234, 240),
                panel: Color32::from_rgb(255, 255, 255),
                widget_bg: Color32::from_rgb(212, 216, 226),
                field: Color32::from_rgb(255, 255, 255),
                fg: Color32::from_rgb(30, 32, 38),
                title: Color32::from_rgb(65, 70, 82),
                secondary: Color32::from_rgb(110, 115, 128),
                accent: Color32::from_rgb(110, 80, 210),
                accent_text: Color32::WHITE,
                hover: Color32::from_rgb(225, 228, 236),
                border: Color32::from_rgb(205, 208, 218),
                warning: Color32::from_rgb(210, 55, 55),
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
