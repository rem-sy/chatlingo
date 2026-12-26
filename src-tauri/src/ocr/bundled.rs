use super::{decode_ocr_pixels, LocalBackend, LocalLanguage, LocalLanguages};
use tesseract_rs::{embedded_languages, TessPageSegMode, TesseractAPI};
use windows::Win32::Globalization::GetUserDefaultLocaleName;

struct LanguagePack {
    tag: &'static str,
    name: &'static str,
    model: &'static str,
    aliases: &'static [&'static str],
}

const LANGUAGES: &[LanguagePack] = &[
    LanguagePack { tag: "en-US", name: "English", model: "eng", aliases: &["en", "en-GB", "en-AU", "en-CA", "en-NZ", "en-IN"] },
    LanguagePack { tag: "zh-Hans", name: "简体中文", model: "chi_sim", aliases: &["zh", "zh-CN", "zh-SG", "zh-Hans-CN"] },
    LanguagePack { tag: "zh-Hant", name: "繁體中文", model: "chi_tra", aliases: &["zh-TW", "zh-HK", "zh-MO", "zh-Hant-TW", "zh-Hant-HK"] },
    LanguagePack { tag: "ja-JP", name: "日本語", model: "jpn", aliases: &["ja"] },
    LanguagePack { tag: "ko-KR", name: "한국어", model: "kor", aliases: &["ko"] },
];

impl LanguagePack {
    fn matches(&self, tag: &str) -> bool {
        self.tag.eq_ignore_ascii_case(tag) || self.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(tag))
    }
}

fn installed_packs() -> impl Iterator<Item = &'static LanguagePack> {
    let models = embedded_languages();
    LANGUAGES.iter().filter(move |language| models.contains(&language.model))
}

fn preferred_pack() -> Option<&'static LanguagePack> {
    let mut locale = [0; 85];
    // Windows returns a length including the terminating NUL.
    let length = unsafe { GetUserDefaultLocaleName(&mut locale) };
    let locale = if length > 1 {
        String::from_utf16_lossy(&locale[..length as usize - 1])
    } else {
        String::new()
    };
    installed_packs()
        .find(|language| language.matches(&locale))
        .or_else(|| installed_packs().find(|language| language.model == "eng"))
        .or_else(|| installed_packs().next())
}

pub(super) fn local_languages() -> LocalLanguages {
    LocalLanguages {
        backend: LocalBackend::Bundled,
        installed: installed_packs()
            .map(|language| LocalLanguage {
                tag: language.tag.into(),
                name: language.name.into(),
                aliases: language.aliases,
            })
            .collect(),
        profile_language: preferred_pack().map(|language| language.tag.into()),
    }
}

fn select_language(tag: &str) -> Result<&'static LanguagePack, String> {
    if tag.is_empty() {
        return preferred_pack().ok_or("应用缺少离线 OCR 语言包。请重新安装 ChatLingo。".into());
    }
    installed_packs().find(|language| language.matches(tag)).ok_or_else(|| {
        format!("随附离线 OCR 不支持「{tag}」。请在「剪贴板与截图」中选择列出的语言。")
    })
}

pub(super) fn ensure_language_available(tag: &str) -> Result<(), String> {
    select_language(tag).map(|_| ())
}

pub(super) fn recognize(png: &[u8], tag: &str) -> Result<String, String> {
    let language = select_language(tag)?;
    let pixels = decode_ocr_pixels(png, 4096)?;
    let engine = TesseractAPI::new();
    let result = (|| {
        engine.init_embedded(language.model)?;
        engine.set_page_seg_mode(TessPageSegMode::PSM_AUTO)?;
        let (width, height) = pixels.dimensions();
        engine.set_image(pixels.as_raw(), width as i32, height as i32, 1, width as i32)?;
        engine.set_source_resolution(150)?;
        engine.get_utf8_text()
    })()
    .map_err(|e| format!("离线截图识别失败：{e}"))?;
    let text = result.trim();
    if text.is_empty() {
        return Err("选区中未识别到文字。请缩小选区或选择与文字匹配的 OCR 语言。".into());
    }
    Ok(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_models_cover_packaged_languages_and_their_existing_tags() {
        assert_eq!(local_languages().installed.len(), LANGUAGES.len());
        assert_eq!(select_language("en-GB").unwrap().model, "eng");
        assert_eq!(select_language("zh-CN").unwrap().model, "chi_sim");
        assert_eq!(select_language("zh-TW").unwrap().model, "chi_tra");
        assert!(select_language("").is_ok());
        assert!(ensure_language_available("fr-FR").unwrap_err().contains("不支持"));
    }
}
