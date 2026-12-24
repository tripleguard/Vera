use crate::tools::local_path::{local_path, open_local, pin_directory_tree};
use image::{GenericImageView, ImageDecoder, ImageFormat, ImageReader};
use std::io::{Cursor, Read};
use std::path::Path;

pub(super) struct Picture {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}
/// Relative, named PNG/JPEG only: no directory discovery, remote references, drive
/// prefixes, NTFS streams, shell, hidden folders or cross-root redirects.
pub(super) fn load(workspace: &Path, name: &str) -> Option<Picture> {
    if name.len() > 220
        || name
            .split(['\\', '/'])
            .any(|p| p.starts_with('.') || !crate::windows_name::valid_component(p))
    {
        return None;
    }
    let path = workspace.join(name);
    let kind = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        _ => return None,
    };
    let _pins = pin_directory_tree(path.parent()?).ok()?;
    let file = open_local(&local_path(path.to_str()?)?, true).ok()?;
    let meta = file.metadata().ok()?;
    const LIMIT: u64 = 5 * 1024 * 1024;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut raw = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut raw).ok()?;
    if raw.len() as u64 > LIMIT || image::guess_format(&raw).ok()? != kind {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(raw), kind);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(6000);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut dec = reader.into_decoder().ok()?;
    let (w, h) = dec.dimensions();
    if u64::from(w) * u64::from(h) > 12_000_000 {
        return None;
    }
    let orientation = dec.orientation().ok();
    let mut pic = image::DynamicImage::from_decoder(dec).ok()?;
    if let Some(o) = orientation {
        pic.apply_orientation(o)
    }
    if pic.width() > 1440 || pic.height() > 1000 {
        pic = pic.thumbnail(1440, 1000)
    }
    let (width, height) = pic.dimensions();
    let mut bytes = Cursor::new(Vec::new());
    pic.write_to(&mut bytes, ImageFormat::Png).ok()?; // embed pixels, never EXIF/GPS or local path
    Some(Picture {
        width,
        height,
        bytes: bytes.into_inner(),
    })
}
