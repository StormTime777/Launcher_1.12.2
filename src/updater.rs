use crate::installer::{build_http_client, ProgressCallback, ProgressUpdate};
use crate::settings::LauncherPaths;
use anyhow::{Context, Result};
use futures_util::StreamExt;
use serde_json::Value;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub const GITHUB_REPO: &str = "StormTime777/Launcher_1.12.2";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub download_url: String,
}

fn report(cb: &Option<ProgressCallback>, percent: u8, status: impl Into<String>) {
    if let Some(f) = cb {
        f(ProgressUpdate {
            percent: percent.min(100),
            status: status.into(),
        });
    }
}

/// Удаляет старый .exe.old после обновления (с ожиданием завершения старого процесса)
pub fn cleanup_old_binary() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    let mut old_os = current_exe.as_os_str().to_os_string();
    old_os.push(".old");
    let old_exe = PathBuf::from(old_os);

    if !old_exe.exists() {
        return;
    }

    if fs::remove_file(&old_exe).is_ok() {
        return;
    }

    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(250));
            if !old_exe.exists() || fs::remove_file(&old_exe).is_ok() {
                break;
            }
        }
    });
}

fn parse_version(tag: &str) -> (u32, u32, u32) {
    let clean = tag.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next().unwrap_or(clean);
    let mut parts = core.split('.').filter_map(|p| p.parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_newer_version(latest_tag: &str, current: &str) -> bool {
    parse_version(latest_tag) > parse_version(current)
}

pub async fn check_for_update() -> Result<Option<UpdateInfo>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .user_agent("DeltaLauncher-Updater/1.0")
        .build()?;

    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let resp = client.get(&url).send().await?;
    if !resp.status().is_success() {
        return Ok(None);
    }

    let release: Value = resp.json().await?;
    let tag_name = release["tag_name"].as_str().unwrap_or("").trim();
    if tag_name.is_empty() || !is_newer_version(tag_name, CURRENT_VERSION) {
        return Ok(None);
    }

    let assets = release["assets"]
        .as_array()
        .context("В релизе отсутствуют файлы")?;

    let download_url = assets
        .iter()
        .find_map(|asset| {
            let name = asset["name"].as_str()?;
            let dl = asset["browser_download_url"].as_str()?;
            if name.to_ascii_lowercase().ends_with(".exe") && !dl.is_empty() {
                Some(dl.to_string())
            } else {
                None
            }
        })
        .context("В новом релизе не найден .exe файл")?;

    let clean_version = tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(Some(UpdateInfo {
        version: clean_version,
        download_url,
    }))
}

fn is_valid_windows_exe(path: &Path) -> Result<bool> {
    let meta = fs::metadata(path)?;
    if meta.len() < 100 * 1024 {
        return Ok(false);
    }
    let mut f = File::open(path)?;
    let mut header = [0u8; 2];
    if f.read_exact(&mut header).is_err() {
        return Ok(false);
    }
    Ok(&header == b"MZ")
}

pub async fn download_and_apply_update(
    paths: &LauncherPaths,
    info: &UpdateInfo,
    progress: Option<ProgressCallback>,
) -> Result<()> {
    paths.initialize()?;
    report(
        &progress,
        2,
        format!("Скачивание обновления v{}...", info.version),
    );

    let client = build_http_client()?;
    let resp = client
        .get(&info.download_url)
        .send()
        .await?
        .error_for_status()?;
    let total_size = resp.content_length().unwrap_or(0);

    let temp_exe = paths.temp.join("launcher_update.exe");
    let _ = fs::remove_file(&temp_exe);

    let mut stream = resp.bytes_stream();
    let mut file = tokio::fs::File::create(&temp_exe).await?;
    let mut downloaded: u64 = 0;

    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;

        if total_size > 0 {
            let pct = (2 + (downloaded * 88) / total_size).min(90) as u8;
            let mb_done = downloaded as f64 / (1024.0 * 1024.0);
            let mb_total = total_size as f64 / (1024.0 * 1024.0);
            report(
                &progress,
                pct,
                format!("Скачивание обновления: {mb_done:.1} / {mb_total:.1} МБ"),
            );
        }
    }
    file.flush().await?;
    drop(file);

    if !is_valid_windows_exe(&temp_exe)? {
        let _ = fs::remove_file(&temp_exe);
        anyhow::bail!("Скачанный файл обновления повреждён или не является исполняемым файлом Windows.");
    }

    report(&progress, 95, "Установка обновления и перезапуск...");

    let current_exe = std::env::current_exe()
        .context("Не удалось определить путь к текущему файлу лаунчера")?;
    let mut old_os = current_exe.as_os_str().to_os_string();
    old_os.push(".old");
    let old_exe = PathBuf::from(old_os);

    let _ = fs::remove_file(&old_exe);
    fs::rename(&current_exe, &old_exe)
        .context("Не удалось переименовать текущий .exe (возможно, нет прав записи в эту папку)")?;

    if let Err(e) = fs::copy(&temp_exe, &current_exe) {
        let _ = fs::rename(&old_exe, &current_exe);
        return Err(e).context("Не удалось записать новую версию лаунчера");
    }
    let _ = fs::remove_file(&temp_exe);

    report(&progress, 100, "Перезапуск лаунчера...");

    std::process::Command::new(&current_exe)
        .args(std::env::args_os().skip(1))
        .spawn()
        .context("Обновление установлено, но не удалось перезапустить лаунчер автоматически")?;

    std::process::exit(0);
}