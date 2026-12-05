//! Bounded cache of derived previews. The public-file handler authorizes the
//! attachment before looking here, including on cache hits.

use axum::body::Bytes;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::{
    collections::VecDeque,
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;

const EDGE: u32 = 256;
const SOURCE_BYTES: u64 = 32 * 1024 * 1024;
const SOURCE_EDGE: u32 = 8192;
const SOURCE_PIXELS: u64 = 32_000_000;
const DECODE_BYTES: u64 = 160 * 1024 * 1024;
const CACHE_ENTRIES: usize = 64;

struct Cached {
    id: i64,
    revision: String,
    image: Bytes,
}

pub(crate) struct Thumbnails {
    entries: Mutex<VecDeque<Cached>>,
    workers: Arc<Semaphore>,
}

impl Default for Thumbnails {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            workers: Arc::new(Semaphore::new(2)),
        }
    }
}

pub(crate) fn supports(mime: &str, name: &str) -> bool {
    match mime.split(';').next().unwrap_or_default() {
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" => true,
        "" | "application/octet-stream" => name.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp"
            )
        }),
        _ => false,
    }
}

impl Thumbnails {
    fn cached(&self, id: i64, revision: &str) -> Option<Bytes> {
        let mut entries = self.entries.lock().unwrap();
        let index = entries
            .iter()
            .position(|entry| entry.id == id && entry.revision == revision)?;
        let entry = entries.remove(index)?;
        let image = entry.image.clone();
        entries.push_back(entry);
        Some(image)
    }

    pub async fn get(&self, id: i64, revision: String, path: PathBuf) -> Option<Bytes> {
        if let Some(image) = self.cached(id, &revision) {
            return Some(image);
        }

        let permit = self.workers.clone().acquire_owned().await.ok()?;
        if let Some(image) = self.cached(id, &revision) {
            return Some(image);
        }
        let image = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            render(&path)
        })
        .await
        .ok()??;
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|entry| entry.id != id);
        if entries.len() == CACHE_ENTRIES {
            entries.pop_front();
        }
        entries.push_back(Cached {
            id,
            revision,
            image: image.clone(),
        });
        Some(image)
    }
}

fn render(path: &Path) -> Option<Bytes> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > SOURCE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(SOURCE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > SOURCE_BYTES {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
    ) {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(SOURCE_EDGE);
    limits.max_image_height = Some(SOURCE_EDGE);
    limits.max_alloc = Some(DECODE_BYTES);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if width > SOURCE_EDGE
        || height > SOURCE_EDGE
        || u64::from(width) * u64::from(height) > SOURCE_PIXELS
        || decoder.total_bytes() > DECODE_BYTES
    {
        return None;
    }
    let image = DynamicImage::from_decoder(decoder).ok()?;
    let image = if width > EDGE || height > EDGE {
        image.thumbnail(EDGE, EDGE)
    } else {
        image
    };
    let mut preview = Cursor::new(Vec::new());
    // Always write an 8-bit preview so it fits within the desktop's small response limit.
    image
        .into_rgba8()
        .write_to(&mut preview, ImageFormat::Png)
        .ok()?;
    Some(Bytes::from(preview.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    #[tokio::test]
    async fn renders_and_caches_a_previously_uploaded_large_image() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("old.PNG");
        let mut seed = 12345_u32;
        let image = ImageBuffer::from_fn(1200, 800, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [red, green, blue, _] = seed.to_le_bytes();
            Rgb([red, green, blue])
        });
        image.save_with_format(&path, ImageFormat::Png).unwrap();
        assert!(path.metadata().unwrap().len() > 512 * 1024);
        assert!(supports("application/octet-stream", "old.PNG"));

        let cache = Thumbnails::default();
        let bytes = cache.get(10, "digest".into(), path.clone()).await.unwrap();
        assert!(bytes.len() < 512 * 1024);
        let dimensions = image::load_from_memory(&bytes).unwrap();
        assert_eq!(dimensions.width(), EDGE);
        assert_eq!(dimensions.height(), 171);

        std::fs::write(&path, b"invalid replacement").unwrap();
        assert_eq!(
            cache.get(10, "digest".into(), path.clone()).await,
            Some(bytes)
        );
        assert!(cache.get(10, "new digest".into(), path).await.is_none());
    }
}
