use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::time::Duration;

const MCLOGS_API_URL: &str = "https://api.mclo.gs/1/log";
const MAX_LOG_BYTES: usize = 2 * 1024 * 1024; // 2 МБ (ограничение хвоста для огромных latest.log)

#[derive(Deserialize)]
struct McLogsResponse {
    success: bool,
    url: Option<String>,
    error: Option<String>,
}

pub fn upload_to_mclogs(content: &str) -> Result<String> {
    let trimmed = if content.len() > MAX_LOG_BYTES {
        let mut start = content.len() - MAX_LOG_BYTES;
        while start < content.len() && !content.is_char_boundary(start) {
            start += 1;
        }
        &content[start..]
    } else {
        content
    };

    if trimmed.trim().is_empty() {
        anyhow::bail!("Лог пуст — нечего отправлять на MCLogs.");
    }

    let payload = trimmed.to_string();
    let rt = tokio::runtime::Runtime::new().context("Не удалось создать Tokio runtime")?;

    rt.block_on(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("DeltaLauncher-CrashUploader/1.2.2")
            .build()
            .context("Ошибка инициализации HTTP-клиента")?;

        let resp = client
            .post(MCLOGS_API_URL)
            .form(&[("content", payload.as_str())])
            .send()
            .await
            .context("Не удалось подключиться к api.mclo.gs")?;

        let parsed: McLogsResponse = resp
            .json()
            .await
            .context("Некорректный ответ от сервера MCLogs")?;

        if parsed.success {
            parsed
                .url
                .ok_or_else(|| anyhow!("Сервер MCLogs не вернул ссылку"))
        } else {
            Err(anyhow!(
                "{}",
                parsed
                    .error
                    .unwrap_or_else(|| "Неизвестная ошибка API MCLogs".to_string())
            ))
        }
    })
}
