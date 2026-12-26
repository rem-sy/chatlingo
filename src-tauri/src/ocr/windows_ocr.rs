use super::{LocalLanguage, LocalLanguages};
use image::{ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

const LANGUAGE_HELP: &str = "请在 Windows「时间和语言」→「语言和区域」安装对应语言的光学字符识别功能，再在 ChatLingo 设置中刷新语言列表。";

pub(crate) fn ensure_local_available() -> Result<(), String> {
    let mut length = 0;
    // Ask for the required length only. Windows reports the process's package
    // identity independently of where the executable is stored.
    let status = unsafe { GetCurrentPackageFullName(&mut length, None) };
    match status {
        ERROR_INSUFFICIENT_BUFFER => Ok(()),
        APPMODEL_ERROR_NO_PACKAGE => Err(
            "Windows 本机 OCR 需要以 MSIX 安装并运行的 ChatLingo。当前安装方式暂不支持。可在「剪贴板与截图」中选择云端视觉模型，每次发送前需确认。".into(),
        ),
        _ => Err(format!("无法查询 Windows 应用包标识（错误 {}）。请重新打开 ChatLingo 后重试。", status.0)),
    }
}

// The command runs on a blocking worker. Match each successful RoInitialize
// call with RoUninitialize on the same thread, after dropping WinRT objects.
struct Apartment;

impl Apartment {
    fn initialize() -> Result<Self, String> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|e| format!("无法启动 Windows 本机识别：{e}"))?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(crate) fn local_languages() -> Result<LocalLanguages, String> {
    ensure_local_available()?;
    let _apartment = Apartment::initialize()?;
    let installed = (|| -> windows::core::Result<_> {
        let languages = OcrEngine::AvailableRecognizerLanguages()?;
        let mut installed = Vec::new();
        for index in 0..languages.Size()? {
            let lang = languages.GetAt(index)?;
            installed.push(LocalLanguage {
                tag: lang.LanguageTag()?.to_string(),
                name: lang.NativeName()?.to_string(),
            });
        }
        Ok(installed)
    })()
    .map_err(|e| format!("无法读取 Windows OCR 语言：{e}"))?;
    let profile_language = OcrEngine::TryCreateFromUserProfileLanguages()
        .and_then(|engine| engine.RecognizerLanguage())
        .and_then(|language| language.LanguageTag())
        .ok()
        .map(|tag| tag.to_string());

    Ok(LocalLanguages { installed, profile_language })
}

pub(super) fn recognize(png: &[u8], language_tag: &str) -> Result<String, String> {
    let _apartment = Apartment::initialize()?;
    let engine = select_engine(language_tag)?;
    let max_size = OcrEngine::MaxImageDimension()
        .map_err(|e| format!("无法读取本机识别的尺寸限制：{e}"))?;
    let bitmap = to_bitmap(png, max_size)?;
    let text = (|| -> windows::core::Result<String> {
        let lines = engine.RecognizeAsync(&bitmap)?.join()?.Lines()?;
        let mut text_lines = Vec::new();
        for index in 0..lines.Size()? {
            text_lines.push(lines.GetAt(index)?.Text()?.to_string());
        }
        Ok(text_lines.join("\n"))
    })()
    .map_err(|e| format!("Windows 本机识别出错：{e}"))?;
    if text.trim().is_empty() {
        return Err("选区中未识别到文字。请缩小选区或选择与文字匹配的 OCR 语言。".into());
    }
    Ok(text)
}

fn select_engine(language_tag: &str) -> Result<OcrEngine, String> {
    if language_tag.is_empty() {
        return OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
            format!("Windows 首选语言没有可用的 OCR。请在 ChatLingo 选择一个已安装的 OCR 语言。{LANGUAGE_HELP}")
        });
    }

    let language = Language::CreateLanguage(&HSTRING::from(language_tag))
        .map_err(|_| format!("无法使用 OCR 语言「{language_tag}」。{LANGUAGE_HELP}"))?;
    let supported = OcrEngine::IsLanguageSupported(&language)
        .map_err(|e| format!("无法查询 Windows OCR 语言：{e}"))?;
    if !supported {
        return Err(format!("Windows 未安装 OCR 语言「{language_tag}」。{LANGUAGE_HELP}"));
    }
    OcrEngine::TryCreateFromLanguage(&language)
        .map_err(|e| format!("无法启动 OCR 语言「{language_tag}」：{e}"))
}

fn to_bitmap(png: &[u8], max_size: u32) -> Result<SoftwareBitmap, String> {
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
    let pixels = image.into_luma8();
    let bitmap = (|| -> windows::core::Result<_> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(pixels.as_raw())?;
        SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            pixels.width() as i32,
            pixels.height() as i32,
        )
    })();
    bitmap.map_err(|e| format!("无法准备本机 OCR 图像：{e}"))
}
