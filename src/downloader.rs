use crate::installer::{
    build_http_client, detect_archive_format, extract_archive, ProgressCallback, ProgressUpdate,
};
use crate::settings::LauncherPaths;
use anyhow::{Context, Result};
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use walkdir::WalkDir;

fn report(cb: &Option<ProgressCallback>, percent: u8, status: impl Into<String>) {
    if let Some(f) = cb {
        f(ProgressUpdate {
            percent: percent.min(100),
            status: status.into(),
        });
    }
}

fn is_yandex_disk_url(url: &str) -> bool {
    url.contains("disk.yandex.") || url.contains("yadi.sk")
}

fn is_minecraft_inside_url(url: &str) -> bool {
    url.contains("minecraft-inside.ru")
}

fn extract_google_drive_id(url: &str) -> Option<&str> {
    if let Some(rest) = url.split("drive.google.com/file/d/").nth(1) {
        let id = rest.split(['/', '?', '&']).next()?;
        if !id.is_empty() {
            return Some(id);
        }
    }

    if url.contains("drive.google.com") || url.contains("docs.google.com") {
        if let Some(query) = url.split('?').nth(1) {
            for pair in query.split('&') {
                if let Some(id) = pair.strip_prefix("id=") {
                    if !id.is_empty() {
                        return Some(id);
                    }
                }
            }
        }
    }

    None
}

fn extract_mc_inside_download_links(html: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let needle = "/download/";
    let mut search_from = 0;

    while let Some(rel_idx) = html[search_from..].find(needle) {
        let abs_idx = search_from + rel_idx;
        let after = &html[abs_idx + needle.len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();

        if !digits.is_empty() {
            let full_url = format!("https://minecraft-inside.ru/download/{digits}/");
            if !found.iter().any(|(_, u)| u == &full_url) {
                found.push((abs_idx, full_url));
            }
        }

        search_from = abs_idx + needle.len();
    }

    found
}

async fn resolve_minecraft_inside_url(client: &Client, url: &str) -> Result<String> {
    if let Some(rest) = url.split("minecraft-inside.ru/download/").nth(1) {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return Ok(format!("https://minecraft-inside.ru/download/{digits}/"));
        }
    }

    let html = client
        .get(url)
        .header("Referer", "https://minecraft-inside.ru/")
        .send()
        .await
        .context("Не удалось открыть страницу на Minecraft Inside")?
        .error_for_status()
        .context("Minecraft Inside вернул ошибку при загрузке страницы")?
        .text()
        .await
        .context("Не удалось прочитать HTML страницы Minecraft Inside")?;

    let links = extract_mc_inside_download_links(&html);
    if links.is_empty() {
        anyhow::bail!(
            "На странице Minecraft Inside не найдена ссылка для скачивания архива.\nПопробуй скопировать прямую ссылку вида https://minecraft-inside.ru/download/..."
        );
    }

    if links.len() > 1 {
        for (pos, link) in &links {
            let start = pos.saturating_sub(350);
            let end = (*pos + 350).min(html.len());
            let mut safe_start = start;
            while safe_start > 0 && !html.is_char_boundary(safe_start) {
                safe_start -= 1;
            }
            let mut safe_end = end;
            while safe_end < html.len() && !html.is_char_boundary(safe_end) {
                safe_end += 1;
            }
            if html[safe_start..safe_end].contains("1.12.2") {
                return Ok(link.clone());
            }
        }
    }

    Ok(links[0].1.clone())
}

async fn resolve_download_url(client: &Client, raw_url: &str) -> Result<String> {
    let url = raw_url.trim();

    if is_minecraft_inside_url(url) {
        return resolve_minecraft_inside_url(client, url).await;
    }

    if is_yandex_disk_url(url) {
        let api_resp: Value = client
            .get("https://cloud-api.yandex.net/v1/disk/public/resources/download")
            .query(&[("public_key", url)])
            .send()
            .await
            .context("Не удалось обратиться к API Яндекс.Диска")?
            .error_for_status()
            .context("Яндекс.Диск отклонил ссылку (проверь, что файл открыт по ссылке)")?
            .json()
            .await
            .context("Некорректный ответ API Яндекс.Диска")?;

        let href = api_resp["href"]
            .as_str()
            .context("В ответе Яндекс.Диска отсутствует прямая ссылка на скачивание")?;

        return Ok(href.to_string());
    }

    if url.contains("dropbox.com") {
        if url.contains("dl=0") {
            return Ok(url.replace("dl=0", "dl=1"));
        }
        if !url.contains("dl=1") {
            let sep = if url.contains('?') { '&' } else { '?' };
            return Ok(format!("{url}{sep}dl=1"));
        }
    }

    if let Some(id) = extract_google_drive_id(url) {
        return Ok(format!(
            "https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"
        ));
    }

    Ok(url.to_string())
}

pub fn remove_tl_mods(game_dir: &Path) -> Result<()> {
    let mods_dir = game_dir.join("mods");
    if !mods_dir.exists() {
        return Ok(());
    }

    const TL_PATTERNS: &[&str] = &[
        "tl-mod",
        "tl_mod",
        "tl-skin-cape",
        "tl_skin_cape",
        "tlskincape",
    ];

    for entry in WalkDir::new(&mods_dir)
        .min_depth(1)
        .max_depth(2)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let name_lower = entry.file_name().to_string_lossy().to_lowercase();
        if TL_PATTERNS.iter().any(|pat| name_lower.contains(pat)) {
            let _ = fs::remove_file(entry.path());
        }
    }

    Ok(())
}

pub async fn download_and_install_pack(
    paths: &LauncherPaths,
    build_url: &str,
    _force_update: bool,
    progress: Option<ProgressCallback>,
) -> Result<()> {
    let trimmed_source = build_url.trim().trim_matches('"');
    let local_candidate = Path::new(trimmed_source);

    let archive_path = paths.temp.join("modpack.archive");
    let extract_dir = paths.temp.join("pack_extract");
    let _ = fs::remove_file(&archive_path);
    let _ = fs::remove_dir_all(&extract_dir);

    let source_label = if local_candidate.is_file() {
        report(&progress, 15, "Копирование локального архива сборки...");
        let src = local_candidate.to_path_buf();
        let dst = archive_path.clone();
        tokio::task::spawn_blocking(move || fs::copy(&src, &dst)).await??;
        trimmed_source.to_string()
    } else {
        report(&progress, 0, "Получение ссылки на сборку...");

        let client = build_http_client()?;
        let download_url = resolve_download_url(&client, trimmed_source).await?;

        report(&progress, 2, "Скачивание сборки...");
        let mut req = client.get(&download_url);
        if is_minecraft_inside_url(&download_url) {
            req = req.header("Referer", "https://minecraft-inside.ru/");
        }

        let resp = req.send().await?.error_for_status()?;
        let total_size = resp.content_length().unwrap_or(0);

        let mut stream = resp.bytes_stream();
        let mut file = tokio::fs::File::create(&archive_path).await?;
        let mut downloaded: u64 = 0;

        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            file.write_all(&bytes).await?;
            downloaded += bytes.len() as u64;

            if total_size > 0 {
                let pct = (2 + (downloaded * 73) / total_size).min(75) as u8;
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = total_size as f64 / (1024.0 * 1024.0);
                report(
                    &progress,
                    pct,
                    format!("Скачивание сборки: {mb_done:.1} / {mb_total:.1} МБ"),
                );
            } else {
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                report(&progress, 40, format!("Скачивание сборки: {mb_done:.1} МБ"));
            }
        }
        file.flush().await?;
        drop(file);
        download_url
    };

    if detect_archive_format(&archive_path)?.is_none() {
        let _ = fs::remove_file(&archive_path);
        anyhow::bail!(
            "Файл или ссылка не является ZIP/RAR-архивом (сервер вернул HTML-страницу или файл повреждён).\n\nИсточник:\n{source_label}"
        );
    }

    report(&progress, 78, "Распаковка архива сборки...");
    let archive_clone = archive_path.clone();
    let extract_clone = extract_dir.clone();
    tokio::task::spawn_blocking(move || extract_archive(&archive_clone, &extract_clone)).await??;

    report(&progress, 88, "Поиск и установка файлов сборки...");
    let game_dir = paths.game.clone();
    let extract_for_copy = extract_dir.clone();

    tokio::task::spawn_blocking(move || -> Result<()> {
        let pack_root = find_pack_root(&extract_for_copy);

        // Защита от случайной установки ресурс-пака вместо сборки (иначе clean_game_dirs снесёт моды и миры)
        if is_resource_pack_root(&pack_root) {
            anyhow::bail!(
                "Выбранный архив является ресурс-паком (содержит pack.mcmeta и assets), а не сборкой.\nПомести его в папку game\\resourcepacks, а в поле сборки укажи архив с модами/картой."
            );
        }

        clean_game_dirs(&game_dir)?;
        copy_pack_contents(&pack_root, &game_dir, true)?;
        remove_tl_mods(&game_dir)?;
        Ok(())
    })
    .await??;

    let _ = fs::remove_file(&archive_path);
    let _ = fs::remove_dir_all(&extract_dir);

    report(&progress, 100, "Сборка установлена.");
    Ok(())
}

fn is_resource_pack_root(root: &Path) -> bool {
    let has_mcmeta = root.join("pack.mcmeta").is_file();
    let has_assets = root.join("assets").is_dir();
    let has_modpack_markers = ["mods", "config", "saves", "shaderpacks", "scripts"]
        .iter()
        .any(|m| root.join(m).exists());

    has_mcmeta && has_assets && !has_modpack_markers
}

fn clean_game_dirs(game_dir: &Path) -> Result<()> {
    const KEEP_ENTRIES: &[&str] = &[
        "assets",
        "libraries",
        "natives",
        "versions",
        "launcher_profiles.json",
    ];

    if let Ok(entries) = std::fs::read_dir(game_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();

            if KEEP_ENTRIES.iter().any(|keep| keep.eq_ignore_ascii_case(&name_str)) {
                continue;
            }

            let path = entry.path();
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    Ok(())
}

fn find_pack_root(extract_dir: &Path) -> PathBuf {
    // 1. Ищем папки .minecraft / minecraft, но ИСКЛЮЧАЕМ assets/minecraft (внутренность ресурс-паков)
    let mut mc_dirs: Vec<(usize, PathBuf)> = WalkDir::new(extract_dir)
        .min_depth(1)
        .max_depth(5)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_dir())
        .filter(|e| {
            let name = e.file_name().to_string_lossy();
            let is_mc_name =
                name.eq_ignore_ascii_case(".minecraft") || name.eq_ignore_ascii_case("minecraft");
            if !is_mc_name {
                return false;
            }

            // Если родительская папка называется assets (например, resourcepacks/Pack/assets/minecraft), это ресурс-пак
            let parent_is_assets = e
                .path()
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().eq_ignore_ascii_case("assets"))
                .unwrap_or(false);

            !parent_is_assets
        })
        .map(|e| (e.depth(), e.into_path()))
        .collect();

    mc_dirs.sort_by_key(|(depth, _)| *depth);
    if let Some((_, path)) = mc_dirs.into_iter().next() {
        return path;
    }

    // 2. Ищем корень по маркерам сборки (mods, config, saves, resourcepacks и т.д.)
    const MARKERS: &[&str] = &[
        "mods",
        "config",
        "saves",
        "resourcepacks",
        "shaderpacks",
        "scripts",
        "options.txt",
        "servers.dat",
    ];

    let mut marker_parents: Vec<(usize, PathBuf)> = WalkDir::new(extract_dir)
        .min_depth(1)
        .max_depth(5)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy();
            MARKERS.iter().any(|m| name.eq_ignore_ascii_case(m))
        })
        .filter_map(|e| e.path().parent().map(|p| (e.depth(), p.to_path_buf())))
        .collect();

    marker_parents.sort_by_key(|(depth, _)| *depth);
    if let Some((_, path)) = marker_parents.into_iter().next() {
        return path;
    }

    if let Ok(entries) = fs::read_dir(extract_dir) {
        let items: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
        if items.len() == 1 && items[0].is_dir() {
            return items[0].clone();
        }
    }

    extract_dir.to_path_buf()
}

fn copy_pack_contents(src: &Path, dst: &Path, is_root: bool) -> Result<()> {
    const PROTECTED_ROOT_DIRS: &[&str] = &["versions", "libraries", "assets", "natives", "runtime"];

    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        let src_path = entry.path();
        let dst_path = dst.join(&file_name);

        if entry.file_type()?.is_dir() {
            if is_root
                && PROTECTED_ROOT_DIRS
                    .iter()
                    .any(|p| name_str.eq_ignore_ascii_case(p))
            {
                continue;
            }
            copy_pack_contents(&src_path, &dst_path, false)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}
