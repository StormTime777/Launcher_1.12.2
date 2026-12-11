use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct LauncherPaths {
    pub base: PathBuf,
    pub game: PathBuf,
    pub runtime: PathBuf,
    pub java8: PathBuf,
    pub java_exe: PathBuf,
    pub authlib_injector: PathBuf,
    pub versions: PathBuf,
    pub libraries: PathBuf,
    pub assets: PathBuf,
    pub natives: PathBuf,
    pub temp: PathBuf,
    pub setting_dir: PathBuf,
    pub settings_file: PathBuf,
    pub log_file: PathBuf,
}

impl LauncherPaths {
    pub fn new() -> Result<Self> {
        let is_local_dir = |p: &PathBuf| {
            let s = p.to_string_lossy();
            !s.is_empty() && !s.starts_with(r"\\") && !s.starts_with("//")
        };

        let root_dir = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(is_local_dir)
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .filter(is_local_dir)
            })
            .or_else(|| dirs::config_dir().filter(is_local_dir))
            .unwrap_or_else(|| PathBuf::from(r"C:\LauncherData"));

        let base = root_dir.join(".launcher");
        let game = base.join("game");
        let runtime = base.join("runtime");
        let java8 = runtime.join("java8");
        let java_exe = java8.join("bin").join("java.exe");
        let authlib_injector = runtime.join("authlib-injector.jar");
        let versions = game.join("versions");
        let libraries = game.join("libraries");
        let assets = game.join("assets");
        let natives = game.join("natives");
        let temp = base.join("temp");
        let setting_dir = base.join("setting");
        let settings_file = setting_dir.join("settings.json");
        let log_file = game.join("launcher.log");

        Ok(Self {
            base,
            game,
            runtime,
            java8,
            java_exe,
            authlib_injector,
            versions,
            libraries,
            assets,
            natives,
            temp,
            setting_dir,
            settings_file,
            log_file,
        })
    }

    pub fn initialize(&self) -> Result<()> {
        fs::create_dir_all(&self.base)?;
        fs::create_dir_all(&self.game)?;
        fs::create_dir_all(&self.runtime)?;
        fs::create_dir_all(&self.versions)?;
        fs::create_dir_all(&self.libraries)?;
        fs::create_dir_all(&self.assets)?;
        fs::create_dir_all(&self.natives)?;
        fs::create_dir_all(&self.temp)?;
        fs::create_dir_all(&self.setting_dir)?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<LauncherSettings> {
        if !self.settings_file.exists() {
            let default = LauncherSettings::default();
            self.save_settings(&default)?;
            return Ok(default);
        }

        let text = fs::read_to_string(&self.settings_file)
            .context("Не удалось прочитать settings.json")?;
        let settings: LauncherSettings = serde_json::from_str(&text).unwrap_or_default();
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &LauncherSettings) -> Result<()> {
        fs::create_dir_all(&self.setting_dir)?;
        let json = serde_json::to_string_pretty(settings)?;
        fs::write(&self.settings_file, json)?;
        Ok(())
    }

    pub fn write_log(&self, line: &str) {
        let _ = fs::create_dir_all(&self.game);
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_file)
        {
            let _ = writeln!(
                f,
                "[{}] {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                line
            );
        }
    }
}

fn default_ram() -> u32 {
    4
}

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    "dark".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct LauncherSettings {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub build_url: String,
    #[serde(default)]
    pub installed_build_url: String,
    #[serde(default = "default_ram")]
    pub ram_gb: u32,
    #[serde(default)]
    pub java_args: String,
    #[serde(default)]
    pub no_gui: bool,
    #[serde(default = "default_true")]
    pub use_ely_by: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            username: String::new(),
            build_url: String::new(),
            installed_build_url: String::new(),
            ram_gb: default_ram(),
            java_args: String::new(),
            no_gui: false,
            use_ely_by: true,
            theme: default_theme(),
        }
    }
}
