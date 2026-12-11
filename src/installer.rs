use crate::settings::LauncherPaths;
use anyhow::{anyhow, Context, Result};
use fs2::FileExt;
use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use walkdir::WalkDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const MINECRAFT_VERSION: &str = "1.12.2";
pub const FORGE_VERSION: &str = "14.23.5.2860";

const JAVA_DOWNLOAD_URL: &str =
    "https://api.adoptium.net/v3/binary/latest/8/ga/windows/x64/jdk/hotspot/normal/eclipse";
const AUTHLIB_INJECTOR_URL: &str =
    "https://github.com/yushijinhun/authlib-injector/releases/download/v1.2.8/authlib-injector-1.2.8.jar";
const FORGE_INSTALLER_URL: &str =
    "https://maven.minecraftforge.net/net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860-installer.jar";
const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const OPTIFINE_FILENAME: &str = "OptiFine_1.12.2_HD_U_G5.jar";
const OPTIFINE_MIRROR_URL: &str =
    "https://github.com/StormTime777/Launcher_1.12.2/releases/download/assets/OptiFine_1.12.2_HD_U_G5.jar";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Rar,
}

pub fn detect_archive_format(path: &Path) -> Result<Option<ArchiveFormat>> {
    let mut f = File::open(path)?;
    let mut header = [0u8; 8];
    let n = f.read(&mut header)?;
    if n >= 2 && &header[..2] == b"PK" {
        return Ok(Some(ArchiveFormat::Zip));
    }
    if n >= 6 && &header[..6] == b"Rar!\x1A\x07" {
        return Ok(Some(ArchiveFormat::Rar));
    }
    Ok(None)
}

#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    pub percent: u8,
    pub status: String,
}

pub type ProgressCallback = Arc<dyn Fn(ProgressUpdate) + Send + Sync>;

fn report(cb: &Option<ProgressCallback>, percent: u8, status: impl Into<String>) {
    if let Some(f) = cb {
        f(ProgressUpdate {
            percent: percent.min(100),
            status: status.into(),
        });
    }
}

pub fn build_http_client() -> Result<Client> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(30 * 60))
        .user_agent("DeltaLauncher-Rust/1.0")
        .build()?)
}

pub async fn install_minecraft(
    paths: &LauncherPaths,
    progress: Option<ProgressCallback>,
) -> Result<()> {
    paths.initialize()?;

    let lock_path = paths.temp.join("minecraft-install.lock");
    let lock_file = acquire_file_lock(&lock_path).await?;
    let client = build_http_client()?;

    report(&progress, 0, "Подготовка установки...");
    install_java(&client, paths, &progress).await?;
    install_authlib_injector(&client, paths, &progress).await?;

    report(&progress, 20, "Проверка Minecraft 1.12.2...");
    let version_doc = get_minecraft_version_doc(&client, paths).await?;

    install_client_jar(&client, paths, &version_doc, &progress).await?;
    install_libraries(&client, paths, &version_doc, &progress).await?;
    install_forge(&client, paths, &progress).await?;
    install_assets(&client, paths, &version_doc, &progress).await?;

    report(&progress, 100, "Установка Minecraft завершена.");
    let _ = lock_file.unlock();
    Ok(())
}

pub async fn ensure_vanilla_profile(paths: &LauncherPaths) -> Result<()> {
    let client = build_http_client()?;
    let version_doc = get_minecraft_version_doc(&client, paths).await?;
    install_libraries(&client, paths, &version_doc, &None).await?;
    Ok(())
}

async fn acquire_file_lock(lock_path: &Path) -> Result<File> {
    if let Some(p) = lock_path.parent() {
        fs::create_dir_all(p)?;
    }
    for _ in 0..120 {
        let file = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(lock_path)?;
        if file.try_lock_exclusive().is_ok() {
            return Ok(file);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    anyhow::bail!("Не удалось получить блокировку установки: {}", lock_path.display());
}

async fn install_java(
    client: &Client,
    paths: &LauncherPaths,
    progress: &Option<ProgressCallback>,
) -> Result<()> {
    if is_java_valid(&paths.java_exe) {
        report(progress, 20, "Java 8 x64 уже установлена.");
        return Ok(());
    }

    report(progress, 1, "Скачивание Java 8 x64...");
    let zip_path = paths.temp.join("java8.zip");
    let extract_path = paths.temp.join("java8_extract");
    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_dir_all(&extract_path);

    download_file(client, JAVA_DOWNLOAD_URL, &zip_path).await?;

    report(progress, 10, "Распаковка Java 8...");
    let zip_clone = zip_path.clone();
    let extract_clone = extract_path.clone();
    tokio::task::spawn_blocking(move || extract_zip(&zip_clone, &extract_clone)).await??;

    let java_exe = WalkDir::new(&extract_path)
        .into_iter()
        .filter_map(|e| e.ok())
        .find(|e| {
            e.file_name().to_string_lossy().eq_ignore_ascii_case("java.exe")
                && e.path()
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case("bin"))
                    .unwrap_or(false)
        })
        .map(|e| e.into_path())
        .context("В архиве Java не найден bin\\java.exe")?;

    let java_root = java_exe
        .parent()
        .and_then(|p| p.parent())
        .context("Некорректная структура архива Java")?;

    if !is_java_valid(&java_exe) {
        anyhow::bail!("Скачанная Java не прошла проверку. Ожидается Java 8 x64.");
    }

    if paths.java8.exists() {
        remove_dir_with_retry(&paths.java8).await?;
    }
    move_dir_with_retry(java_root, &paths.java8).await?;

    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_dir_all(&extract_path);

    if !is_java_valid(&paths.java_exe) {
        anyhow::bail!("Java не установилась в {}", paths.java_exe.display());
    }

    report(progress, 20, "Java 8 x64 установлена.");
    Ok(())
}

async fn install_authlib_injector(
    client: &Client,
    paths: &LauncherPaths,
    progress: &Option<ProgressCallback>,
) -> Result<()> {
    if paths.authlib_injector.exists() {
        return Ok(());
    }
    report(progress, 21, "Скачивание authlib-injector (Ely.by)...");
    download_file(client, AUTHLIB_INJECTOR_URL, &paths.authlib_injector).await?;
    Ok(())
}

fn is_java_valid(java_path: &Path) -> bool {
    if !java_path.exists() {
        return false;
    }
    let mut cmd = std::process::Command::new(java_path);
    cmd.args(["-XshowSettings:properties", "-version"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(output) = cmd.output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let lower = combined.to_lowercase();

    let is_java8 = combined.contains("1.8.") || combined.contains("version \"8");
    let is_x64 = lower.contains("sun.arch.data.model = 64") || lower.contains("64-bit");
    is_java8 && is_x64
}

async fn get_minecraft_version_doc(client: &Client, paths: &LauncherPaths) -> Result<Value> {
    let manifest: Value = client
        .get(VERSION_MANIFEST_URL)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let version_url = manifest["versions"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|v| v["id"].as_str() == Some(MINECRAFT_VERSION))
                .and_then(|v| v["url"].as_str())
        })
        .context("Не найдена версия Minecraft 1.12.2")?;

    let json_text = client
        .get(version_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let vanilla_dir = paths.versions.join(MINECRAFT_VERSION);
    fs::create_dir_all(&vanilla_dir)?;
    fs::write(vanilla_dir.join(format!("{MINECRAFT_VERSION}.json")), &json_text)?;

    Ok(serde_json::from_str(&json_text)?)
}

async fn install_client_jar(
    client: &Client,
    paths: &LauncherPaths,
    version: &Value,
    progress: &Option<ProgressCallback>,
) -> Result<()> {
    report(progress, 22, "Проверка клиентского JAR...");
    let client_obj = &version["downloads"]["client"];
    let url = client_obj["url"].as_str().context("Нет URL клиентского JAR")?;
    let sha1 = client_obj["sha1"].as_str().context("Нет SHA1 клиентского JAR")?;

    let jar_path = paths
        .versions
        .join(MINECRAFT_VERSION)
        .join(format!("{MINECRAFT_VERSION}.jar"));
    download_verified_file(client, url, &jar_path, sha1).await?;

    report(progress, 30, "Клиентский JAR Minecraft готов.");
    Ok(())
}

async fn install_libraries(
    client: &Client,
    paths: &LauncherPaths,
    version: &Value,
    progress: &Option<ProgressCallback>,
) -> Result<()> {
    report(progress, 31, "Проверка библиотек Minecraft...");

    let mut files: Vec<(String, String, String)> = Vec::new();
    if let Some(libs) = version["libraries"].as_array() {
        for lib in libs {
            if !is_library_allowed(lib) {
                continue;
            }
            let downloads = &lib["downloads"];
            if let Some(art) = downloads.get("artifact") {
                push_lib_file(&mut files, art);
            }
            if let (Some(win_cls), Some(classifiers)) = (
                lib["natives"]["windows"].as_str(),
                downloads.get("classifiers"),
            ) {
                let cls = win_cls.replace("${arch}", "64");
                if let Some(native) = classifiers.get(&cls) {
                    push_lib_file(&mut files, native);
                }
            }
        }
    }

    let total = files.len();
    let completed = Arc::new(AtomicUsize::new(0));

    let results: Vec<Result<()>> = stream::iter(files)
        .map(|(url, rel_path, sha1)| {
            let client = client.clone();
            let dest = paths.libraries.join(rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
            let completed = completed.clone();
            let progress = progress.clone();
            async move {
                download_verified_file(&client, &url, &dest, &sha1).await?;
                let c = completed.fetch_add(1, Ordering::Relaxed) + 1;
                if c % 10 == 0 || c == total {
                    report(&progress, 31, format!("Библиотеки Minecraft: {c} / {total}"));
                }
                Ok(())
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;

    for r in results {
        r?;
    }
    Ok(())
}

fn push_lib_file(out: &mut Vec<(String, String, String)>, elem: &Value) {
    if let (Some(url), Some(path), Some(sha1)) = (
        elem["url"].as_str(),
        elem["path"].as_str(),
        elem["sha1"].as_str(),
    ) {
        if !url.is_empty() && !path.is_empty() && !sha1.is_empty() {
            out.push((url.to_string(), path.to_string(), sha1.to_string()));
        }
    }
}

fn clean_win_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\")
        .unwrap_or(s.as_ref())
        .to_string()
}

async fn install_forge(
    client: &Client,
    paths: &LauncherPaths,
    progress: &Option<ProgressCallback>,
) -> Result<()> {
    let forge_id = format!("{MINECRAFT_VERSION}-forge-{FORGE_VERSION}");
    let forge_json = paths.versions.join(&forge_id).join(format!("{forge_id}.json"));
    let client_jar = paths
        .versions
        .join(MINECRAFT_VERSION)
        .join(format!("{MINECRAFT_VERSION}.jar"));

    if is_forge_valid(&forge_json, &client_jar, &paths.libraries) {
        report(progress, 65, "Forge уже установлен и проверен.");
        return Ok(());
    }

    report(progress, 32, "Скачивание установщика Forge...");
    let installer_path = paths.temp.join("forge-installer.jar");
    download_file(client, FORGE_INSTALLER_URL, &installer_path).await?;

    let profiles = paths.game.join("launcher_profiles.json");
    if !profiles.exists() {
        let _ = fs::write(&profiles, "{\"profiles\":{}}");
    }

    report(progress, 40, "Установка Forge 1.12.2...");
    let installer_arg = clean_win_path(&installer_path);
    let game_dir_arg = clean_win_path(&paths.game);

    let mut cmd = tokio::process::Command::new(&paths.java_exe);
    cmd.current_dir(&game_dir_arg)
        .arg("-jar")
        .arg(&installer_arg)
        .arg("--installClient")
        .arg(&game_dir_arg);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().await.context("Не удалось запустить установщик Forge")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    paths.write_log(&format!("Forge installer output:\n{stdout}\n{stderr}"));

    if !output.status.success() {
        anyhow::bail!("Установщик Forge завершился с ошибкой:\n{stderr}\n{stdout}");
    }

    let generated = find_forge_json(&paths.versions)
        .context("Forge завершил установку, но JSON-профиль не найден")?;

    if !is_forge_valid(&generated, &client_jar, &paths.libraries) {
        anyhow::bail!("Forge создал профиль, но проверка библиотек не пройдена");
    }

    let _ = fs::remove_file(&installer_path);
    report(progress, 65, "Forge успешно установлен и проверен.");
    Ok(())
}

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

pub fn find_forge_json(versions_dir: &Path) -> Option<PathBuf> {
    let expected = format!("{MINECRAFT_VERSION}-forge-{FORGE_VERSION}");
    for entry in WalkDir::new(versions_dir).into_iter().filter_map(|e| e.ok()) {
        if entry.path().extension().and_then(|s| s.to_str()) == Some("json") {
            if let Ok(text) = fs::read_to_string(entry.path()) {
                if let Ok(val) = serde_json::from_str::<Value>(&text) {
                    if val["id"]
                        .as_str()
                        .map(|id| id.eq_ignore_ascii_case(&expected))
                        .unwrap_or(false)
                    {
                        return Some(entry.into_path());
                    }
                }
            }
        }
    }
    None
}

fn is_forge_valid(json_path: &Path, client_jar: &Path, libraries_dir: &Path) -> bool {
    if !json_path.exists() || !client_jar.exists() {
        return false;
    }
    let Ok(text) = fs::read_to_string(json_path) else { return false; };
    let Ok(root) = serde_json::from_str::<Value>(&text) else { return false; };

    let id = root["id"].as_str().unwrap_or("");
    let jar = root["jar"].as_str().unwrap_or(MINECRAFT_VERSION);
    if !id.to_lowercase().contains(&FORGE_VERSION.to_lowercase()) || jar != MINECRAFT_VERSION {
        return false;
    }
    if root.get("minecraftArguments").is_none() {
        return false;
    }
    let Some(libs) = root["libraries"].as_array() else { return false; };

    for lib in libs {
        if !is_library_allowed(lib) {
            continue;
        }
        let rel_path = lib["downloads"]["artifact"]["path"]
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| lib["name"].as_str().and_then(maven_name_to_path));

        if let Some(p) = rel_path {
            let full = libraries_dir.join(p.replace('/', std::path::MAIN_SEPARATOR_STR));
            if !full.exists() {
                return false;
            }
        }
    }
    true
}

async fn install_assets(
    client: &Client,
    paths: &LauncherPaths,
    version: &Value,
    progress: &Option<ProgressCallback>,
) -> Result<()> {
    report(progress, 66, "Получение данных Minecraft Assets...");
    let idx = &version["assetIndex"];
    let id = idx["id"].as_str().context("Нет assetIndex.id")?;
    let url = idx["url"].as_str().context("Нет assetIndex.url")?;
    let sha1 = idx["sha1"].as_str().context("Нет assetIndex.sha1")?;

    let index_path = paths.assets.join("indexes").join(format!("{id}.json"));
    download_verified_file(client, url, &index_path, sha1).await?;

    let index_doc: Value = serde_json::from_str(&fs::read_to_string(&index_path)?)?;
    let objects = index_doc["objects"]
        .as_object()
        .context("Некорректный формат Asset Index")?;

    let hashes: Vec<String> = objects
        .values()
        .filter_map(|v| v["hash"].as_str())
        .filter(|h| h.len() >= 2)
        .map(|h| h.to_string())
        .collect();

    let total = hashes.len();
    let completed = Arc::new(AtomicUsize::new(0));
    let objects_dir = paths.assets.join("objects");
    fs::create_dir_all(&objects_dir)?;

    report(progress, 68, format!("Скачивание Minecraft Assets: {total} файлов..."));

    let results: Vec<Result<()>> = stream::iter(hashes)
        .map(|hash| {
            let client = client.clone();
            let prefix = hash[..2].to_string();
            let dest = objects_dir.join(&prefix).join(&hash);
            let url = format!("https://resources.download.minecraft.net/{prefix}/{hash}");
            let completed = completed.clone();
            let progress = progress.clone();
            async move {
                download_verified_file(&client, &url, &dest, &hash).await?;
                let c = completed.fetch_add(1, Ordering::Relaxed) + 1;
                if c % 20 == 0 || c == total {
                    let pct = 68 + ((31 * c) / total.max(1)) as u8;
                    report(&progress, pct, format!("Minecraft Assets: {c} / {total}"));
                }
                Ok(())
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;

    for r in results {
        r?;
    }
    report(progress, 99, "Minecraft Assets установлены.");
    Ok(())
}

pub fn is_library_allowed(lib: &Value) -> bool {
    let Some(rules) = lib["rules"].as_array() else {
        return true;
    };
    let mut allowed = false;
    for rule in rules {
        let action = rule["action"].as_str().unwrap_or("allow");
        let mut matches = true;
        if let Some(os) = rule.get("os") {
            if let Some(name) = os["name"].as_str() {
                if !name.is_empty() && !name.eq_ignore_ascii_case("windows") {
                    matches = false;
                }
            }
            if let Some(arch) = os["arch"].as_str() {
                if !arch.is_empty() && arch != "x86_64" && arch != "amd64" {
                    matches = false;
                }
            }
        }
        if matches {
            allowed = action == "allow";
        }
    }
    allowed
}

pub fn maven_name_to_path(name: &str) -> Option<String> {
    let (coord, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = if parts.len() > 3 {
        format!("-{}", parts[3])
    } else {
        String::new()
    };
    Some(format!("{group}/{artifact}/{version}/{artifact}-{version}{classifier}.{ext}"))
}

async fn download_file(client: &Client, url: &str, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("download");
    let res = client.get(url).send().await?.error_for_status()?;
    let mut stream = res.bytes_stream();
    let mut file = tokio::fs::File::create(&tmp).await?;
    while let Some(chunk) = stream.next().await {
        file.write_all(&chunk?).await?;
    }
    file.flush().await?;
    drop(file);
    move_file_with_retry(&tmp, dest).await?;
    Ok(())
}

async fn download_verified_file(
    client: &Client,
    url: &str,
    dest: &Path,
    expected_sha1: &str,
) -> Result<()> {
    if dest.exists() && verify_sha1(dest, expected_sha1).unwrap_or(false) {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }

    for attempt in 1..=3 {
        let tmp = dest.with_extension(format!("tmp.{attempt}"));
        let res = async {
            let resp = client.get(url).send().await?.error_for_status()?;
            let mut stream = resp.bytes_stream();
            let mut file = tokio::fs::File::create(&tmp).await?;
            while let Some(chunk) = stream.next().await {
                file.write_all(&chunk?).await?;
            }
            file.flush().await?;
            drop(file);

            if !verify_sha1(&tmp, expected_sha1)? {
                return Err(anyhow!("SHA1 скачанного файла не совпадает"));
            }
            move_file_with_retry(&tmp, dest).await?;
            Ok(())
        }
        .await;

        match res {
            Ok(()) => return Ok(()),
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                if attempt == 3 {
                    return Err(e.context(format!("Не удалось скачать: {url}")));
                }
                tokio::time::sleep(Duration::from_secs(attempt)).await;
            }
        }
    }
    unreachable!()
}

fn verify_sha1(path: &Path, expected: &str) -> Result<bool> {
    let mut file = File::open(path)?;
    let mut hasher = Sha1::new();
    std::io::copy(&mut file, &mut hasher)?;
    let actual = hex::encode(hasher.finalize());
    Ok(actual.eq_ignore_ascii_case(expected))
}

fn decode_zip_name(raw: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }

    raw.iter()
        .map(|&b| match b {
            0x00..=0x7F => b as char,
            0x80..=0xAF => char::from_u32(0x0410 + (b - 0x80) as u32).unwrap_or('_'),
            0xE0..=0xEF => char::from_u32(0x0440 + (b - 0xE0) as u32).unwrap_or('_'),
            0xF0 => 'Ё',
            0xF1 => 'ё',
            0xFC => '№',
            _ => '_',
        })
        .collect()
}

fn sanitize_windows_path(raw_name: &str) -> Option<PathBuf> {
    let normalized = raw_name.replace('\\', "/");
    let mut clean = PathBuf::new();

    for part in normalized.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        let mut sanitized: String = part
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
                c if (c as u32) < 0x20 => '_',
                _ => c,
            })
            .collect();

        while sanitized.ends_with([' ', '.']) {
            sanitized.pop();
        }

        if sanitized.is_empty() {
            return None;
        }
        clean.push(sanitized);
    }

    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn extract_archive(archive_path: &Path, target_dir: &Path) -> Result<()> {
    match detect_archive_format(archive_path)? {
        Some(ArchiveFormat::Zip) => extract_zip(archive_path, target_dir),
        Some(ArchiveFormat::Rar) => extract_rar(archive_path, target_dir),
        None => anyhow::bail!("Неподдерживаемый формат архива (ожидается ZIP или RAR)."),
    }
}

pub fn extract_zip(zip_path: &Path, target_dir: &Path) -> Result<()> {
    fs::create_dir_all(target_dir)?;
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let decoded_name = decode_zip_name(entry.name_raw());

        let Some(safe_rel) = sanitize_windows_path(&decoded_name) else {
            continue;
        };

        if safe_rel
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("__MACOSX"))
            .unwrap_or(false)
        {
            continue;
        }

        let out_path = target_dir.join(safe_rel);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .with_context(|| format!("Не удалось создать папку: {}", out_path.display()))?;
        } else {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p)
                    .with_context(|| format!("Не удалось создать папку: {}", p.display()))?;
            }
            let mut out = File::create(&out_path)
                .with_context(|| format!("Не удалось создать файл: {}", out_path.display()))?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

pub fn extract_rar(rar_path: &Path, target_dir: &Path) -> Result<()> {
    fs::create_dir_all(target_dir)?;
    let mut archive = unrar::Archive::new(rar_path)
        .open_for_processing()
        .context("Не удалось открыть RAR-архив (возможно, он повреждён или запаролен)")?;

    while let Some(header) = archive
        .read_header()
        .context("Ошибка чтения заголовка RAR-архива")?
    {
        let raw_name = header.entry().filename.to_string_lossy().to_string();
        let is_file = header.entry().is_file();

        let Some(safe_rel) = sanitize_windows_path(&raw_name) else {
            archive = header.skip().context("Ошибка пропуска записи RAR")?;
            continue;
        };

        if safe_rel
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("__MACOSX"))
            .unwrap_or(false)
        {
            archive = header.skip().context("Ошибка пропуска записи RAR")?;
            continue;
        }

        let out_path = target_dir.join(safe_rel);
        if is_file {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p)
                    .with_context(|| format!("Не удалось создать папку: {}", p.display()))?;
            }
            archive = header
                .extract_to(&out_path)
                .with_context(|| format!("Не удалось распаковать файл из RAR: {}", out_path.display()))?;
        } else {
            fs::create_dir_all(&out_path)
                .with_context(|| format!("Не удалось создать папку: {}", out_path.display()))?;
            archive = header.skip().context("Ошибка перехода к следующему файлу RAR")?;
        }
    }

    Ok(())
}

async fn move_file_with_retry(from: &Path, to: &Path) -> Result<()> {
    for i in 0..10 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        if i == 9 {
            fs::copy(from, to)?;
            let _ = fs::remove_file(from);
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(())
}

async fn move_dir_with_retry(from: &Path, to: &Path) -> Result<()> {
    for i in 0..20 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        if i == 19 {
            anyhow::bail!("Не удалось переместить папку {} -> {}", from.display(), to.display());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(())
}

async fn remove_dir_with_retry(path: &Path) -> Result<()> {
    for i in 0..10 {
        if !path.exists() || fs::remove_dir_all(path).is_ok() {
            return Ok(());
        }
        if i == 9 {
            anyhow::bail!("Не удалось удалить папку {}", path.display());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(())
}
