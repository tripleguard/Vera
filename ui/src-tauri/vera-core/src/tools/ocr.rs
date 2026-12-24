use super::{
    local_path::{end_quote, local_path, open_local, quoted_literal},
    ToolResult,
};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const NAME: &str = "recognize_image_text";
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PIXELS: u64 = 8_000_000;
const MAX_TEXT: usize = 6_000;

pub(crate) struct Request(String);

impl Request {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let at = text.find(|ch| end_quote(ch).is_some())?;
        if !matches!(
            text[..at].trim_end().to_lowercase().as_str(),
            "распознай текст на изображении"
                | "распознайте текст на изображении"
                | "распознай текст с изображения"
                | "извлеки текст с изображения" | "read text from image" | "recognize text in image" | "extract text from image"
        ) {
            return None;
        }
        let (path, tail) = quoted_literal(&text[at..])?;
        matches!(tail.trim(), "" | "." | "?").then(|| Self(path.to_owned()))
    }

    pub fn arguments(&self) -> Value {
        json!({"path": self.0})
    }

    pub fn execute(&self, stop: &AtomicBool) -> ToolResult {
        let result = self.read_and_recognize(stop);
        match result {
            Ok((text, language)) if text.trim().is_empty() => ToolResult::ok(format!(
                "Windows OCR ({language}) не нашёл текст на изображении."
            )),
            Ok((text, language)) => {
                let mut chars = text.trim().chars();
                let excerpt: String = chars.by_ref().take(MAX_TEXT).collect();
                if chars.next().is_some() {
                    ToolResult::partial(
                        "ocr_output_limit",
                        format!(
                            "Windows OCR ({language}), первые {MAX_TEXT} символов:\n\n{excerpt}"
                        ),
                    )
                } else {
                    ToolResult::ok(format!("Windows OCR ({language}):\n\n{excerpt}"))
                }
            }
            Err(error) => error,
        }
    }

    fn read_and_recognize(&self, stop: &AtomicBool) -> Result<(String, String), ToolResult> {
        let path = local_path(&self.0).ok_or_else(|| {
            ToolResult::error(
                "invalid_path",
                "Укажите полный локальный путь к изображению.",
            )
        })?;
        let extension = Path::new(&path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let signature = match extension.as_str() {
            "png" => b"\x89PNG\r\n\x1a\n".as_slice(),
            "jpg" | "jpeg" => b"\xff\xd8\xff".as_slice(),
            _ => {
                return Err(ToolResult::error(
                    "unsupported_image",
                    "Для локального распознавания выберите PNG или JPEG.",
                ))
            }
        };
        check_stop(stop)?;
        let unreadable = || {
            ToolResult::error(
                "image_unreadable",
                "Не удалось прочитать локальное изображение.",
            )
        };
        let file = open_local(&path, true).map_err(|_| unreadable())?;
        let metadata = file.metadata().map_err(|_| unreadable())?;
        if !metadata.is_file() {
            return Err(unreadable());
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(image_limit());
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unreadable())?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(image_limit());
        }
        if !bytes.starts_with(signature) {
            return Err(unreadable());
        }
        recognize(&bytes, stop, None)
    }
}

fn image_limit() -> ToolResult {
    ToolResult::error(
        "image_limit",
        "Изображение превышает лимит Windows OCR: 8 МиБ, 8 млн пикселей или максимально допустимую длину стороны.",
    )
}

fn check_stop(stop: &AtomicBool) -> Result<(), ToolResult> {
    if stop.load(Ordering::Acquire) {
        return Err(ToolResult::error("cancelled", "Распознавание отменено."));
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn recognize(
    _: &[u8],
    _: &AtomicBool,
    _: Option<&str>,
) -> Result<(String, String), ToolResult> {
    Err(ToolResult::error(
        "ocr_unavailable",
        "Требуется Windows OCR.",
    ))
}

#[cfg(windows)]
struct Apartment;

#[cfg(windows)]
impl Apartment {
    fn enter() -> Result<Self, ToolResult> {
        use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| {
            ToolResult::error("ocr_unavailable", "Не удалось запустить Windows OCR.")
        })?;
        Ok(Self)
    }
}

#[cfg(windows)]
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::WinRT::RoUninitialize() };
    }
}

#[cfg(windows)]
pub(crate) fn recognize(
    bytes: &[u8],
    stop: &AtomicBool,
    language: Option<&str>,
) -> Result<(String, String), ToolResult> {
    let _exclusive = OcrMutex::acquire()?;
    check_stop(stop)?;
    let _apartment = Apartment::enter()?;
    let stream = stream_from_bytes(bytes).map_err(invalid_image)?;
    let engine = if let Some(tag) = language {
        use windows::{core::HSTRING, Globalization::Language, Media::Ocr::OcrEngine};
        Language::CreateLanguage(&HSTRING::from(tag))
            .ok()
            .filter(|language| OcrEngine::IsLanguageSupported(language).unwrap_or(false))
            .and_then(|language| OcrEngine::TryCreateFromLanguage(&language).ok())
    } else {
        ocr_engine()
    }
    .ok_or_else(|| {
        ToolResult::error(
            "ocr_language_unavailable",
            "Windows OCR не нашёл установленный язык распознавания.",
        )
    })?;
    let text = recognize_stream(&stream, &engine, stop)?;
    let language = engine
        .RecognizerLanguage()
        .and_then(|language| language.LanguageTag())
        .map_err(|_| {
            ToolResult::error("ocr_unavailable", "Не удалось определить язык Windows OCR.")
        })?;
    Ok((text, language.to_string_lossy()))
}

#[cfg(windows)]
fn stream_from_bytes(
    bytes: &[u8],
) -> windows::core::Result<windows::Storage::Streams::InMemoryRandomAccessStream> {
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    let stream = InMemoryRandomAccessStream::new()?;
    let output = stream.GetOutputStreamAt(0)?;
    let writer = DataWriter::CreateDataWriter(&output)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    Ok(stream)
}

#[cfg(windows)]
fn invalid_image(_: windows::core::Error) -> ToolResult {
    ToolResult::error(
        "invalid_image",
        "Windows не смогла декодировать изображение.",
    )
}

#[cfg(windows)]
fn recognize_stream(
    stream: &windows::Storage::Streams::InMemoryRandomAccessStream,
    engine: &windows::Media::Ocr::OcrEngine,
    stop: &AtomicBool,
) -> Result<String, ToolResult> {
    use windows::{
        Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat},
        Media::Ocr::OcrEngine,
    };
    let decoder = BitmapDecoder::CreateAsync(stream)
        .and_then(|operation| operation.join())
        .map_err(invalid_image)?;
    let width = decoder.PixelWidth().map_err(invalid_image)?;
    let height = decoder.PixelHeight().map_err(invalid_image)?;
    let limit = OcrEngine::MaxImageDimension().map_err(invalid_image)?;
    if width == 0
        || height == 0
        || width.max(height) > limit
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(image_limit());
    }
    check_stop(stop)?;
    let bitmap = decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)
        .and_then(|operation| operation.join())
        .map_err(invalid_image)?;
    check_stop(stop)?;
    let text = engine
        .RecognizeAsync(&bitmap)
        .and_then(|operation| operation.join())
        .and_then(|result| result.Text())
        .map_err(|_| ToolResult::error("ocr_failed", "Windows OCR завершился с ошибкой."))?;
    Ok(text.to_string_lossy())
}

#[cfg(windows)]
pub(super) fn pdf_pages(bytes: &[u8], pages: &[u32], stop: &AtomicBool) -> Vec<(u32, String)> {
    use windows::{
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Storage::Streams::InMemoryRandomAccessStream,
    };

    fn read_pages(bytes: &[u8], pages: &[u32], stop: &AtomicBool) -> Option<Vec<(u32, String)>> {
        let _exclusive = OcrMutex::acquire().ok()?;
        let _apartment = Apartment::enter().ok()?;
        let engine = ocr_engine()?;
        let input = stream_from_bytes(bytes).ok()?;
        let document = PdfDocument::LoadFromStreamAsync(&input).ok()?.join().ok()?;
        let mut results = Vec::new();
        for &number in pages {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let rendered = || -> Option<String> {
                let page = document.GetPage(number.checked_sub(1)?).ok()?;
                let size = page.Size().ok()?;
                let long = size.Width.max(size.Height);
                if !long.is_finite() || long <= 0.0 {
                    return None;
                }
                let scale = 2100.0 / long;
                let options = PdfPageRenderOptions::new().ok()?;
                options
                    .SetDestinationWidth((size.Width * scale).clamp(1.0, 2100.0) as u32)
                    .ok()?;
                options
                    .SetDestinationHeight((size.Height * scale).clamp(1.0, 2100.0) as u32)
                    .ok()?;
                let rendered = InMemoryRandomAccessStream::new().ok()?;
                page.RenderWithOptionsToStreamAsync(&rendered, &options)
                    .ok()?
                    .join()
                    .ok()?;
                rendered.Seek(0).ok()?;
                let text = recognize_stream(&rendered, &engine, stop).ok()?;
                text.chars().any(char::is_alphanumeric).then_some(text)
            };
            if let Some(text) = rendered() {
                results.push((number, text));
            }
        }
        Some(results)
    }
    read_pages(bytes, pages, stop).unwrap_or_default()
}

#[cfg(not(windows))]
pub(super) fn pdf_pages(_: &[u8], _: &[u32], _: &AtomicBool) -> Vec<(u32, String)> {
    Vec::new()
}

#[cfg(windows)]
fn ocr_engine() -> Option<windows::Media::Ocr::OcrEngine> {
    use windows::Media::Ocr::OcrEngine;
    if let Ok(languages) = OcrEngine::AvailableRecognizerLanguages() {
        let count = languages.Size().unwrap_or_default();
        for prefix in ["ru", "en"] {
            for language in (0..count).filter_map(|index| languages.GetAt(index).ok()) {
                let tag = language.LanguageTag().unwrap_or_default().to_string_lossy();
                let base = tag.split('-').next().unwrap_or_default();
                if base.eq_ignore_ascii_case(prefix) {
                    if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&language) {
                        return Some(engine);
                    }
                }
            }
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages().ok()
}

#[cfg(windows)]
struct OcrMutex(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl OcrMutex {
    fn acquire() -> Result<Self, ToolResult> {
        use windows_sys::{
            core::w,
            Win32::{
                Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
                System::Threading::{CreateMutexW, WaitForSingleObject},
            },
        };
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, w!("Local\\VeraWindowsOCR")) };
        if handle.is_null() {
            return Err(ToolResult::error(
                "ocr_unavailable",
                "Не удалось запустить Windows OCR.",
            ));
        }
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            _ => {
                unsafe { CloseHandle(handle) };
                Err(ToolResult::error(
                    "ocr_busy",
                    "Windows OCR уже распознаёт другое изображение.",
                ))
            }
        }
    }
}

#[cfg(windows)]
impl Drop for OcrMutex {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::Threading::ReleaseMutex(self.0);
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
