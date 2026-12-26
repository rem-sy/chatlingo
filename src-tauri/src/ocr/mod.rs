use crate::config::{ApiFormat, AppConfig, OcrMode};
use base64::Engine as _;
use serde::Serialize;

#[cfg(windows)]
mod bundled;
#[cfg(windows)]
mod windows_ocr;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LocalBackend {
    Windows,
    Bundled,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalLanguages {
    pub backend: LocalBackend,
    pub installed: Vec<LocalLanguage>,
    pub profile_language: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct LocalLanguage {
    pub tag: String,
    pub name: String,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub aliases: &'static [&'static str],
}

#[cfg(not(windows))]
const LOCAL_UNAVAILABLE: &str = "本机截图识别需要 Windows 系统 OCR。";

#[cfg(not(windows))]
pub(crate) fn ensure_local_available(_language: &str) -> Result<(), String> {
    Err(LOCAL_UNAVAILABLE.into())
}

#[cfg(not(windows))]
pub(crate) fn local_languages() -> Result<LocalLanguages, String> {
    Err(LOCAL_UNAVAILABLE.into())
}

#[cfg(windows)]
fn local_backend() -> Result<LocalBackend, String> {
    if windows_ocr::has_package_identity()? {
        Ok(LocalBackend::Windows)
    } else {
        Ok(LocalBackend::Bundled)
    }
}

#[cfg(windows)]
pub(crate) fn ensure_local_available(language: &str) -> Result<(), String> {
    match local_backend()? {
        LocalBackend::Windows => Ok(()),
        LocalBackend::Bundled => bundled::ensure_language_available(language),
    }
}

#[cfg(windows)]
pub(crate) fn local_languages() -> Result<LocalLanguages, String> {
    match local_backend()? {
        LocalBackend::Windows => windows_ocr::local_languages(),
        LocalBackend::Bundled => Ok(bundled::local_languages()),
    }
}

pub(crate) async fn recognize_screenshot(
    cfg: &AppConfig,
    capture_mode: OcrMode,
    cloud_confirmed: bool,
    image: String,
) -> Result<String, String> {
    if cfg.clipboard.ocr_mode != capture_mode {
        return Err("截图识别模式已变更，请重新框选截图。".into());
    }

    match capture_mode {
        OcrMode::Local => {
            recognize_local(image, cfg.clipboard.ocr_language.clone()).await
        }
        OcrMode::Cloud => {
            if !cloud_confirmed {
                return Err("请确认发送当前选区后再进行云端识别。".into());
            }
            if cfg.engine.api_key.trim().is_empty() {
                return Err("请在设置中填写云端识别用的大模型 API Key。".into());
            }
            if cfg.engine.api_format != ApiFormat::OpenaiCompletions {
                return Err("当前云端截图识别需要 OpenAI Chat 兼容接口和支持图片的模型。".into());
            }
            let png = decode_png_data_url(&image)?;
            crate::engines::vision::extract_text(cfg, &png).await
        }
    }
}

#[cfg(windows)]
async fn recognize_local(image: String, language: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let png = decode_png_data_url(&image)?;
        match local_backend()? {
            LocalBackend::Windows => windows_ocr::recognize(&png, &language),
            LocalBackend::Bundled => bundled::recognize(&png, &language),
        }
    })
    .await
    .map_err(|e| format!("本机识别任务失败：{e}"))?
}

#[cfg(not(windows))]
async fn recognize_local(_image: String, _language: String) -> Result<String, String> {
    Err(LOCAL_UNAVAILABLE.into())
}

#[cfg(windows)]
fn decode_ocr_pixels(png: &[u8], max_size: u32) -> Result<image::GrayImage, String> {
    use image::{ImageFormat, ImageReader, Limits};
    use std::io::Cursor;

    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut image = reader
        .decode()
        .map_err(|_| "无法读取 PNG 截图。请重新框选，或缩小选区后重试。")?;
    if image.width().max(image.height()) > max_size {
        image = image.thumbnail(max_size, max_size);
    }
    Ok(image.into_luma8())
}

fn decode_png_data_url(image: &str) -> Result<Vec<u8>, String> {
    const MAX_BASE64_BYTES: usize = 96 * 1024 * 1024;
    const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
    let payload = image
        .strip_prefix("data:image/png;base64,")
        .ok_or("请重新框选截图。截图须为 PNG 格式。")?;
    if payload.len() > MAX_BASE64_BYTES {
        return Err("截图过大，请缩小选区后重试。".into());
    }
    let png = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|_| "无法读取截图，请重新框选。")?;
    if !png.starts_with(PNG_MAGIC) {
        return Err("无法读取 PNG 截图，请重新框选。".into());
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClipboardConfig;

    #[test]
    fn legacy_vision_settings_default_to_local_ocr() {
        let clipboard: ClipboardConfig =
            serde_json::from_str(r#"{"visionModel":"configured-vision"}"#).unwrap();
        assert_eq!(clipboard.ocr_mode, OcrMode::Local);
        assert_eq!(clipboard.vision_model, "configured-vision");
        assert!(clipboard.ocr_language.is_empty());
    }

    #[tokio::test]
    async fn a_local_capture_cannot_be_submitted_after_switching_to_cloud() {
        let mut cfg = AppConfig::default();
        cfg.clipboard.ocr_mode = OcrMode::Cloud;
        let result = recognize_screenshot(&cfg, OcrMode::Local, false, String::new()).await;
        assert_eq!(result.unwrap_err(), "截图识别模式已变更，请重新框选截图。");
    }

    #[tokio::test]
    async fn cloud_capture_requires_confirmation() {
        let mut cfg = AppConfig::default();
        cfg.clipboard.ocr_mode = OcrMode::Cloud;
        let result = recognize_screenshot(&cfg, OcrMode::Cloud, false, String::new()).await;
        assert_eq!(result.unwrap_err(), "请确认发送当前选区后再进行云端识别。");
    }

    #[test]
    fn rejects_non_png_payloads() {
        assert!(decode_png_data_url("data:image/png;base64,aGVsbG8=").is_err());
        assert!(decode_png_data_url("data:image/jpeg;base64,").is_err());
    }
}
