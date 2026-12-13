use crate::downloader::remove_tl_mods;
use crate::installer::{
    ensure_vanilla_profile, find_forge_json, is_library_allowed, maven_name_to_path,
    FORGE_VERSION, MINECRAFT_VERSION,
};
use crate::settings::LauncherPaths;
use anyhow::{anyhow, Context, Result};
use md5::{Digest, Md5};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
pub struct CrashDetails {
    pub summary: String,
    pub full_log: String,
    pub report_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum LaunchOutcome {
    Clean,
    Crashed(CrashDetails),
}

pub fn launch_minecraft(
    paths: &LauncherPaths,
    username: &str,
    ram_gb: u32,
    java_args: &str,
    use_ely_by: bool,
    on_spawned: Option<Box<dyn FnOnce() + Send>>,
) -> Result<LaunchOutcome> {
    paths.initialize()?;
    let _ = remove_tl_mods(&paths.game);

    let username = username.trim();
    if username.is_empty() {
        anyhow::bail!("Ник не может быть пустым.");
    }
    if !paths.java_exe.exists() {
        anyhow::bail!("Не найдена встроенная Java 8:\n{}", paths.java_exe.display());
    }

    let ram_gb = ram_gb.clamp(1, 32);

    let forge_json_path = find_forge_json(&paths.versions).with_context(|| {
        format!("Не найден профиль Forge {FORGE_VERSION}. Сначала выполни установку.")
    })?;
    paths.write_log(&format!("Forge JSON: {}", forge_json_path.display()));

    let forge: Value = serde_json::from_str(&fs::read_to_string(&forge_json_path)?)?;
    let version_id = forge["id"].as_str().unwrap_or("");
    let base_version = forge["inheritsFrom"].as_str().unwrap_or(MINECRAFT_VERSION);

    let vanilla_json_path = paths
        .versions
        .join(base_version)
        .join(format!("{base_version}.json"));

    if !vanilla_json_path.exists() {
        paths.write_log("Ванильный профиль отсутствует, докачиваю...");
        let rt = tokio::runtime::Runtime::new()?;
        rt.block_on(ensure_vanilla_profile(paths))?;
    }

    let vanilla: Value = serde_json::from_str(&fs::read_to_string(&vanilla_json_path)?)?;

    let main_class = forge["mainClass"]
        .as_str()
        .unwrap_or("net.minecraft.launchwrapper.Launch");
    let mc_args_template = forge["minecraftArguments"]
        .as_str()
        .context("В профиле Forge отсутствует minecraftArguments")?;

    let client_jar = paths
        .versions
        .join(base_version)
        .join(format!("{base_version}.jar"));
    if !client_jar.exists() {
        anyhow::bail!("Не найден клиентский JAR: {}", client_jar.display());
    }

    let mut all_libs: Vec<Value> = Vec::new();
    if let Some(arr) = vanilla["libraries"].as_array() {
        all_libs.extend(arr.iter().cloned());
    }
    if let Some(arr) = forge["libraries"].as_array() {
        all_libs.extend(arr.iter().cloned());
    }

    let mut classpath = build_classpath(paths, &all_libs)?;
    let client_str = client_jar.to_string_lossy().to_string();
    if !classpath.iter().any(|p| p.eq_ignore_ascii_case(&client_str)) {
        classpath.push(client_str);
    }

    extract_natives(paths, &all_libs)?;

    let uuid = if use_ely_by {
        fetch_ely_uuid(username).unwrap_or_else(|| create_offline_uuid(username))
    } else {
        create_offline_uuid(username)
    };
    let asset_index = vanilla["assetIndex"]["id"].as_str().unwrap_or("1.12");

    let args_filled = mc_args_template
        .replace("${auth_player_name}", username)
        .replace("${version_name}", version_id)
        .replace("${game_directory}", &paths.game.to_string_lossy())
        .replace("${assets_root}", &paths.assets.to_string_lossy())
        .replace("${assets_index_name}", asset_index)
        .replace("${auth_uuid}", &uuid)
        .replace("${auth_access_token}", "0")
        .replace("${user_type}", "legacy")
        .replace("${user_properties}", "{}")
        .replace("${version_type}", "release");

    let game_args = split_arguments(&args_filled)?;
    let cp_joined = classpath.join(";");

    let mut cmd = Command::new(&paths.java_exe);
    cmd.current_dir(&paths.game)
        .arg("-Xms512M")
        .arg(format!("-Xmx{ram_gb}G"))
        .arg("-Dfile.encoding=UTF-8");

    if use_ely_by && paths.authlib_injector.exists() {
        cmd.arg(format!(
            "-javaagent:{}=ely.by",
            paths.authlib_injector.display()
        ));
    }

    cmd.arg(format!("-Djava.library.path={}", paths.natives.display()))
        .arg("-Dfml.ignoreInvalidMinecraftCertificates=true")
        .arg("-Dfml.ignorePatchDiscrepancies=true")
        .arg("-Dlog4j2.formatMsgNoLookups=true");

    if !java_args.trim().is_empty() {
        let extra_args = split_arguments(java_args.trim())?;
        cmd.args(&extra_args);
    }

    cmd.arg("-cp")
        .arg(&cp_joined)
        .arg(main_class)
        .args(&game_args);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    paths.write_log(&format!(
        "Запуск Minecraft... Main: {main_class}, RAM: {ram_gb}G, Ely.by: {use_ely_by}"
    ));
    let launch_time = std::time::SystemTime::now();
    let mut child = cmd.spawn().context("Не удалось запустить Java")?;
    paths.write_log(&format!("Minecraft запущен. PID: {}", child.id()));

    // Сразу сигнализируем UI, что процесс Java стартовал (окно можно скрывать)
    if let Some(cb) = on_spawned {
        cb();
    }

    // Ждём завершения процесса на всём протяжении игровой сессии
    let status = child.wait().context("Ошибка ожидания процесса Minecraft")?;
    paths.write_log(&format!("Процесс Minecraft завершён. Статус: {status}"));

    if status.success() {
        return Ok(LaunchOutcome::Clean);
    }

    // В Forge 1.12.2 штатный выход из меню иногда возвращает ненулевой код (например, 1)
    // после записи "Stopping!" в latest.log. Если нового crash-report нет, считаем выход штатным.
    let has_crash_file = find_recent_crash_report(&paths.game, launch_time).is_some()
        || find_recent_hs_err(&paths.game, launch_time).is_some();

    if !has_crash_file && is_graceful_shutdown(&paths.game) {
        paths.write_log("Обнаружено штатное завершение (Stopping!), окно краша не требуется.");
        return Ok(LaunchOutcome::Clean);
    }

    let details = diagnose_crash(paths, launch_time, status.code());
    paths.write_log(&format!("Обнаружен аварийный выход:
{}", details.summary));
    Ok(LaunchOutcome::Crashed(details))
}

fn is_graceful_shutdown(game_dir: &Path) -> bool {
    let latest_log = game_dir.join("logs").join("latest.log");
    let Ok(text) = fs::read_to_string(&latest_log) else {
        return false;
    };

    text.lines().rev().take(15).any(|line| {
        line.contains("Stopping!")
            || line.contains("SoundSystem shutting down...")
            || line.contains("Unloading dimension")
    })
}

fn diagnose_crash(
    paths: &LauncherPaths,
    since: std::time::SystemTime,
    exit_code: Option<i32>,
) -> CrashDetails {
    let code_str = exit_code
        .map(|c| c.to_string())
        .unwrap_or_else(|| "неизвестен".to_string());

    if let Some((report_path, content)) = find_recent_crash_report(&paths.game, since) {
        let short = summarize_crash_text(&content);
        let summary = format!(
            "Minecraft аварийно завершился (код {code_str}).\n\n{short}"
        );
        return CrashDetails {
            summary,
            full_log: content,
            report_path: Some(report_path),
        };
    }

    if let Some((hs_path, content)) = find_recent_hs_err(&paths.game, since) {
        let summary = format!(
            "Критическая ошибка Java / нативных библиотек (код {code_str}).\n\nВозможная причина: сбой драйвера видеокарты, шейдеров или нехватка памяти."
        );
        return CrashDetails {
            summary,
            full_log: content,
            report_path: Some(hs_path),
        };
    }

    let latest_log = paths.game.join("logs").join("latest.log");
    if let Ok(text) = fs::read_to_string(&latest_log) {
        let lower = text.to_lowercase();
        let summary = if lower.contains("outofmemoryerror") {
            format!(
                "Minecraft завершился из-за нехватки оперативной памяти (код {code_str}). Увеличь объём ОЗУ в настройках."
            )
        } else {
            let tail: Vec<&str> = text.lines().rev().take(10).collect();
            if !tail.is_empty() {
                let joined: Vec<&str> = tail.into_iter().rev().collect();
                format!(
                    "Minecraft аварийно завершился (код {code_str}).\n\nПоследние строки latest.log:\n{}",
                    joined.join("\n")
                )
            } else {
                format!("Процесс Minecraft аварийно завершился (код выхода: {code_str}).")
            }
        };

        return CrashDetails {
            summary,
            full_log: text,
            report_path: Some(latest_log),
        };
    }

    let fallback_log = fs::read_to_string(&paths.log_file).unwrap_or_default();
    let summary = format!("Процесс Minecraft аварийно завершился (код выхода: {code_str}).");

    CrashDetails {
        full_log: if fallback_log.trim().is_empty() {
            summary.clone()
        } else {
            fallback_log
        },
        summary,
        report_path: None,
    }
}

fn find_recent_crash_report(
    game_dir: &Path,
    since: std::time::SystemTime,
) -> Option<(PathBuf, String)> {
    let crash_dir = game_dir.join("crash-reports");
    let entries = fs::read_dir(crash_dir).ok()?;
    let threshold = since
        .checked_sub(std::time::Duration::from_secs(2))
        .unwrap_or(since);

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("txt") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if modified >= threshold {
            if newest.as_ref().map_or(true, |(prev_t, _)| modified > *prev_t) {
                newest = Some((modified, path));
            }
        }
    }

    let (_, path) = newest?;
    let content = fs::read_to_string(&path).ok()?;
    Some((path, content))
}

fn find_recent_hs_err(
    game_dir: &Path,
    since: std::time::SystemTime,
) -> Option<(PathBuf, String)> {
    let entries = fs::read_dir(game_dir).ok()?;
    let threshold = since
        .checked_sub(std::time::Duration::from_secs(2))
        .unwrap_or(since);

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.starts_with("hs_err_pid") || !name.ends_with(".log") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if modified >= threshold {
            if newest.as_ref().map_or(true, |(prev_t, _)| modified > *prev_t) {
                newest = Some((modified, path));
            }
        }
    }

    let (_, path) = newest?;
    let content = fs::read_to_string(&path).ok()?;
    Some((path, content))
}

fn summarize_crash_text(content: &str) -> String {
    let lower = content.to_lowercase();
    if lower.contains("outofmemoryerror") {
        return "Причина: нехватка оперативной памяти (OutOfMemoryError). Попробуй выделить больше ОЗУ."
            .to_string();
    }

    let mut description = None;
    let mut caused_by = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if description.is_none() {
            if let Some(rest) = trimmed.strip_prefix("Description:") {
                description = Some(rest.trim().to_string());
            }
        }
        if caused_by.is_none()
            && (trimmed.starts_with("Caused by:")
                || trimmed.contains("MissingModsException")
                || trimmed.contains("LoaderExceptionModCrash"))
        {
            caused_by = Some(trimmed.to_string());
        }
    }

    let mut out = Vec::new();
    if let Some(desc) = description {
        out.push(format!("Причина: {desc}"));
    }
    if let Some(cause) = caused_by {
        out.push(format!("Детали: {cause}"));
    }
    if out.is_empty() {
        out.push("Причина: ошибка инициализации модов или Forge.".to_string());
    }
    out.join("\n")
}

fn build_classpath(paths: &LauncherPaths, libraries: &[Value]) -> Result<Vec<String>> {
    let mut order: Vec<String> = Vec::new();
    let mut by_key: HashMap<String, String> = HashMap::new();

    for lib in libraries {
        if !is_library_allowed(lib) {
            continue;
        }
        let name = lib["name"].as_str();
        let rel_path = lib["downloads"]["artifact"]["path"]
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| {
                if lib.get("natives").is_some() {
                    None
                } else {
                    name.and_then(maven_name_to_path)
                }
            });

        let Some(rel) = rel_path else { continue; };
        let full_path = paths
            .libraries
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));

        if !full_path.exists() {
            anyhow::bail!("Не найдена библиотека:\n{}", full_path.display());
        }

        let full_str = full_path.to_string_lossy().to_string();
        let key = name
            .and_then(get_library_key)
            .unwrap_or_else(|| full_str.to_lowercase());

        if !by_key.contains_key(&key) {
            order.push(key.clone());
        }
        by_key.insert(key, full_str);
    }

    Ok(order.into_iter().filter_map(|k| by_key.remove(&k)).collect())
}

fn get_library_key(name: &str) -> Option<String> {
    let coord = name.split('@').next()?;
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let mut key = format!("{}:{}", parts[0], parts[1]);
    if parts.len() > 3 {
        key.push(':');
        key.push_str(parts[3]);
    }
    Some(key.to_lowercase())
}

fn extract_natives(paths: &LauncherPaths, libraries: &[Value]) -> Result<()> {
    if paths.natives.exists() {
        fs::remove_dir_all(&paths.natives)?;
    }
    fs::create_dir_all(&paths.natives)?;

    let mut processed: HashSet<PathBuf> = HashSet::new();

    for lib in libraries {
        if !is_library_allowed(lib) {
            continue;
        }
        let Some(classifiers) = lib["downloads"].get("classifiers") else {
            continue;
        };
        let cls = lib["natives"]["windows"]
            .as_str()
            .unwrap_or("natives-windows")
            .replace("${arch}", "64");

        let Some(rel_path) = classifiers[&cls]["path"].as_str() else {
            continue;
        };
        let archive_path = paths
            .libraries
            .join(rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));

        if !processed.insert(archive_path.clone()) {
            continue;
        }
        if !archive_path.exists() {
            anyhow::bail!("Не найден native-архив: {}", archive_path.display());
        }

        let file = File::open(&archive_path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let name = entry.name().to_string();
            if entry.is_dir() || name.to_uppercase().starts_with("META-INF/") {
                continue;
            }
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let dest = paths.natives.join(enclosed);
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p)?;
            }
            let mut out = File::create(&dest)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }

    let has_dll = WalkDir::new(&paths.natives)
        .into_iter()
        .filter_map(|e| e.ok())
        .any(|e| {
            e.path()
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("dll"))
                .unwrap_or(false)
        });

    if !has_dll {
        anyhow::bail!("Не удалось извлечь Windows native-библиотеки (.dll).");
    }
    Ok(())
}

fn create_offline_uuid(username: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{username}").as_bytes());
    let mut bytes: [u8; 16] = hasher.finalize().into();

    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    let h = hex::encode(bytes);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn fetch_ely_uuid(username: &str) -> Option<String> {
    let user = username.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().ok()?;
        rt.block_on(async move {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(3))
                .build()
                .ok()?;
            let url = format!("https://authserver.ely.by/api/users/profiles/minecraft/{user}");
            let resp = client.get(url).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let json: Value = resp.json().await.ok()?;
            let id = json["id"].as_str()?;
            if id.len() == 32 {
                Some(format!(
                    "{}-{}-{}-{}-{}",
                    &id[0..8], &id[8..12], &id[12..16], &id[16..20], &id[20..32]
                ))
            } else {
                Some(id.to_string())
            }
        })
    })
    .join()
    .ok()?
}

fn split_arguments(input: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for c in input.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if c.is_whitespace() && !in_quotes {
            if !current.is_empty() {
                result.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if in_quotes {
        return Err(anyhow!("В аргументах Minecraft обнаружены незакрытые кавычки."));
    }
    if !current.is_empty() {
        result.push(current);
    }
    Ok(result)
}
