use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct LauncherSettings {
    #[serde(default = "default_username")]
    pub username: String,
    #[serde(default)]
    pub build_url: String,
    #[serde(default)]
    pub installed_build_url: String,
    #[serde(default)]
    pub java_args: String,
    #[serde(default = "default_ram")]
    pub ram_gb: u32,
    #[serde(default)]
    pub no_gui: bool,
    #[serde(default = "default_true")]
    pub use_ely_by: bool,
    #[serde(default = "default_mc_version")]
    pub minecraft_version: String,
    #[serde(default = "default_forge_version")]
    pub forge_version: String,
    #[serde(default = "default_java_version")]
    pub java_version: u32,
}

fn default_username() -> String { "Player123".to_string() }
fn default_ram() -> u32 { 4 }
fn default_true() -> bool { true }
fn default_mc_version() -> String { "1.12.2".to_string() }
fn default_forge_version() -> String { "14.23.5.2860".to_string() }
fn default_java_version() -> u32 { 8 }

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            username: default_username(),
            build_url: String::new(),
            installed_build_url: String::new(),
            java_args: String::new(),
            ram_gb: default_ram(),
            no_gui: false,
            use_ely_by: true,
            minecraft_version: default_mc_version(),
            forge_version: default_forge_version(),
            java_version: default_java_version(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LauncherPaths {
    pub root: PathBuf,
    pub settings_dir: PathBuf,
    pub settings_file: PathBuf,
    pub game: PathBuf,
    pub versions: PathBuf,
    pub libraries: PathBuf,
    pub assets: PathBuf,
    pub natives: PathBuf,
    pub runtime: PathBuf,
    pub java8: PathBuf,
    pub java_exe: PathBuf,
    pub authlib_injector: PathBuf,
    pub temp: PathBuf,
}

impl LauncherPaths {
    pub fn new() -> Result<Self> {
        let appdata = dirs::config_dir()
            .context("Не удалось определить папку %APPDATA%")?;
        let root = appdata.join(".launcher");
        let settings_dir = root.join("setting");
        let settings_file = settings_dir.join("settings.json");
        let game = root.join("game");
        let versions = game.join("versions");
        let libraries = game.join("libraries");
        let assets = game.join("assets");
        let natives = game.join("natives");
        let runtime = root.join("runtime");
        let java8 = runtime.join("java8");
        let java_exe = java8.join("bin").join("java.exe");
        let authlib_injector = runtime.join("authlib-injector.jar");
        let temp = root.join("temp");

        Ok(Self {
            root,
            settings_dir,
            settings_file,
            game,
            versions,
            libraries,
            assets,
            natives,
            runtime,
            java8,
            java_exe,
            authlib_injector,
            temp,
        })
    }

    pub fn initialize(&self) -> Result<()> {
        for dir in [
            &self.root,
            &self.settings_dir,
            &self.game,
            &self.versions,
            &self.libraries,
            &self.assets,
            &self.natives,
            &self.runtime,
            &self.temp,
        ] {
            fs::create_dir_all(dir)?;
        }
        self.migrate_old_game_folder()?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<LauncherSettings> {
        self.initialize()?;

        if !self.settings_file.exists() {
            let settings = self.load_legacy_or_default();
            self.save_settings(&settings)?;
            return Ok(settings);
        }

        let json = fs::read_to_string(&self.settings_file)?;
        match serde_json::from_str::<LauncherSettings>(&json) {
            Ok(mut settings) => {
                settings.ram_gb = settings.ram_gb.clamp(1, 32);
                if settings.username.trim().is_empty() {
                    settings.username = default_username();
                }
                Ok(settings)
            }
            Err(e) => {
                let backup = self.settings_file.with_extension("json.broken");
                let _ = fs::copy(&self.settings_file, &backup);
                anyhow::bail!(
                    "Не удалось прочитать settings.json.\nПовреждённый файл сохранён как:\n{}\n\n{}",
                    backup.display(),
                    e
                );
            }
        }
    }

    pub fn save_settings(&self, settings: &LauncherSettings) -> Result<()> {
        fs::create_dir_all(&self.settings_dir)?;
        let tmp = self.settings_file.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(settings)?;
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.settings_file)?;
        Ok(())
    }

    fn load_legacy_or_default(&self) -> LauncherSettings {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));

        let read_txt = |name: &str, default: &str| -> String {
            fs::read_to_string(exe_dir.join(name))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| default.to_string())
        };

        let ram = read_txt("ram.txt", "4")
            .parse::<u32>()
            .unwrap_or(4)
            .clamp(1, 32);

        let no_gui = read_txt("nogui.txt", "false").eq_ignore_ascii_case("true");

        LauncherSettings {
            username: read_txt("username.txt", "Player123"),
            build_url: read_txt("build_url.txt", ""),
            installed_build_url: read_txt("installed_build_url.txt", ""),
            ram_gb: ram,
            no_gui,
            ..Default::default()
        }
    }

    fn migrate_old_game_folder(&self) -> Result<()> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));

        let old_game = exe_dir.join("Game");
        let marker = self.root.join("old_game_migrated.txt");
        if !old_game.exists() || marker.exists() {
            return Ok(());
        }

        fs::create_dir_all(&self.game)?;
        copy_dir_no_overwrite(&old_game, &self.game)?;
        fs::write(&marker, Utc::now().to_rfc3339())?;
        Ok(())
    }

    pub fn write_log(&self, message: &str) {
        let _ = fs::create_dir_all(&self.game);
        let log_path = self.game.join("launcher.log");
        let line = format!(
            "[{}] {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            message
        );
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
    }
}

fn copy_dir_no_overwrite(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_no_overwrite(&entry.path(), &target)?;
        } else if !target.exists() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}