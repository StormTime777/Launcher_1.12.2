use super::core::{build_http_client, move_file_with_retry, report, ProgressCallback};
use crate::settings::LauncherPaths;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use std::fs;
use std::path::Path;

const OPTIFINE_FILENAME: &str = "OptiFine_1.12.2_HD_U_G5.jar";
const OPTIFINE_MIRROR_URL: &str =
    "https://github.com/StormTime777/Launcher_1.12.2/releases/download/assets/OptiFine_1.12.2_HD_U_G5.jar";

pub fn has_optifine(mods_dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(mods_dir) else {
        return false;
    };

    entries.flatten().any(|entry| {
        let path = entry.path();
        if !path.is_file() {
            return false;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        name.contains("optifine") && name.ends_with(".jar")
    })
}

pub async fn ensure_optifine(
    paths: &LauncherPaths,
    progress: Option<ProgressCallback>,
) -> Result<()> {
    let mods_dir = paths.game.join("mods");
    fs::create_dir_all(&mods_dir)?;

    if has_optifine(&mods_dir) {
        return Ok(());
    }

    report(&progress, 95, "Установка OptiFine 1.12.2 HD U G5...");
    let client = build_http_client()?;
    let target_path = mods_dir.join(OPTIFINE_FILENAME);

    let bytes = match download_optifine_direct(&client, OPTIFINE_MIRROR_URL).await {
        Ok(b) => b,
        Err(_) => download_optifine_fallback(&client, OPTIFINE_FILENAME)
            .await
            .context("Не удалось скачать OptiFine 1.12.2 HD U G5")?,
    };

    if !bytes.starts_with(b"PK\x03\x04") {
        anyhow::bail!("Скачанный файл OptiFine повреждён или не является JAR");
    }

    let tmp_path = mods_dir.join(format!("{OPTIFINE_FILENAME}.part"));
    fs::write(&tmp_path, &bytes)?;
    move_file_with_retry(&tmp_path, &target_path).await?;

    report(&progress, 100, "OptiFine 1.12.2 установлен.");
    Ok(())
}

async fn download_optifine_direct(client: &Client, url: &str) -> Result<Vec<u8>> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?.to_vec();
    if !bytes.starts_with(b"PK\x03\x04") {
        anyhow::bail!("Некорректный ответ по прямой ссылке");
    }
    Ok(bytes)
}

async fn download_optifine_fallback(client: &Client, filename: &str) -> Result<Vec<u8>> {
    let adload_url = format!("https://optifine.net/adloadx?f={filename}");
    let html = client
        .get(&adload_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let needle = format!("downloadx?f={filename}&x=");
    let start = html
        .find(&needle)
        .ok_or_else(|| anyhow!("Ссылка downloadx не найдена на странице OptiFine"))?;
    let rest = &html[start..];
    let end = rest
        .find(['\'', '"'])
        .ok_or_else(|| anyhow!("Не удалось разобрать токен OptiFine"))?;

    let download_url = format!("https://optifine.net/{}", &rest[..end]);
    let bytes = client
        .get(&download_url)
        .header("Referer", &adload_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?
        .to_vec();

    Ok(bytes)
}
