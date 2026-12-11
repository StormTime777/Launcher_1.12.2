use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct RamRecommendation {
    pub recommended_gb: u32,
    pub mod_count: usize,
    pub total_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub username: String,
    pub build_url: String,
    pub installed_build_url: String,
    pub java_args: String,
    pub ram_gb: u32,
    pub auto_ram: bool,
    pub no_gui: bool,
    pub use_ely_by: bool,
    pub theme: String,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            username: "Player".to_string(),
            build_url: String::new(),
            installed_build_url: String::new(),
            java_args: String::new(),
            ram_gb: 4,
            auto_ram: true,
            no_gui: false,
            use_ely_by: true,
            theme: "dark".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LauncherPaths {
    pub root: PathBuf,
    pub game: PathBuf,
    pub versions: PathBuf,
    pub assets: PathBuf,
    pub libraries: PathBuf,
    pub natives: PathBuf,
    pub temp: PathBuf,
    pub java8: PathBuf,
    pub java_exe: PathBuf,
    pub authlib_injector: PathBuf,
    pub settings_file: PathBuf,
    pub log_file: PathBuf,
}

fn is_network_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.starts_with(r"\")
}

fn resolve_base_dir() -> Result<PathBuf> {
    if let Some(roaming) = dirs::data_dir() {
        if !is_network_path(&roaming) {
            return Ok(roaming.join(".launcher"));
        }
    }

    if let Some(local) = dirs::data_local_dir() {
        if !is_network_path(&local) {
            return Ok(local.join(".launcher"));
        }
    }

    Ok(PathBuf::from(r"C:\LauncherData"))
}

impl LauncherPaths {
    pub fn new() -> Result<Self> {
        let root = resolve_base_dir()?;
        let game = root.join("game");
        let versions = game.join("versions");
        let assets = game.join("assets");
        let libraries = game.join("libraries");
        let natives = game.join("natives");
        let temp = root.join("temp");
        let runtime = root.join("runtime");
        let java8 = runtime.join("jre8");
        let java_exe = java8.join("bin").join("java.exe");
        let authlib_injector = runtime.join("authlib-injector.jar");
        let settings_file = root.join("settings.json");
        let log_file = root.join("launcher.log");

        Ok(Self {
            root,
            game,
            versions,
            assets,
            libraries,
            natives,
            temp,
            java8,
            java_exe,
            authlib_injector,
            settings_file,
            log_file,
        })
    }

    pub fn initialize(&self) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.game)?;
        fs::create_dir_all(&self.versions)?;
        fs::create_dir_all(&self.assets)?;
        fs::create_dir_all(&self.libraries)?;
        fs::create_dir_all(&self.natives)?;
        fs::create_dir_all(&self.temp)?;
        if let Some(parent) = self.java_exe.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(())
    }

    pub fn load_settings(&self) -> Result<LauncherSettings> {
        if !self.settings_file.exists() {
            let defaults = LauncherSettings::default();
            self.save_settings(&defaults)?;
            return Ok(defaults);
        }
        let raw = fs::read_to_string(&self.settings_file)
            .context("Не удалось прочитать settings.json")?;
        let settings = serde_json::from_str(&raw).unwrap_or_default();
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &LauncherSettings) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        let json = serde_json::to_string_pretty(settings)?;
        fs::write(&self.settings_file, json).context("Не удалось сохранить settings.json")?;
        Ok(())
    }

    pub fn write_log(&self, line: &str) {
        let _ = fs::create_dir_all(&self.root);
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_file)
        {
            let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(f, "[{ts}] {line}");
        }
    }

    pub fn recommend_ram(&self, max_system_ram: u32) -> RamRecommendation {
        let mods_dir = self.game.join("mods");
        let mut mod_count = 0usize;
        let mut total_bytes = 0u64;

        if let Ok(entries) = fs::read_dir(&mods_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|ext| ext.eq_ignore_ascii_case("jar"))
                        .unwrap_or(false)
                {
                    mod_count += 1;
                    if let Ok(meta) = entry.metadata() {
                        total_bytes += meta.len();
                    }
                }
            }
        }

        let total_mb = total_bytes as f64 / (1024.0 * 1024.0);
        let estimated_mb = 2048.0 + (mod_count as f64 * 60.0) + (total_mb * 3.5);
        let raw_gb = (estimated_mb / 1024.0).ceil() as u32;

        let safe_max = max_system_ram.saturating_sub(2).max(2).min(max_system_ram);
        let recommended_gb = raw_gb.clamp(2.min(max_system_ram), safe_max);

        RamRecommendation {
            recommended_gb,
            mod_count,
            total_mb,
        }
    }
}
