use anyhow::{Context, Result};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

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
