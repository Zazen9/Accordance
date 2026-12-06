//! Read a photo only when the chat composer receives a user paste.
use crate::file_picker::{PickedFile, too_large};

#[cfg(target_arch = "wasm32")]
pub fn browser_file(
    event: &dioxus::prelude::ClipboardEvent,
) -> Option<(web_sys::File, &'static str)> {
    use wasm_bindgen::JsCast;

    let files = event
        .downcast::<web_sys::Event>()?
        .dyn_ref::<web_sys::ClipboardEvent>()?
        .clipboard_data()?
        .files()?;
    (0..files.length()).find_map(|index| {
        let file = files.get(index)?;
        let name = match file.type_().as_str() {
            "image/png" => "pasted-photo.png",
            "image/jpeg" | "image/jpg" => "pasted-photo.jpg",
            "image/webp" => "pasted-photo.webp",
            "image/gif" => "pasted-photo.gif",
            "image/avif" => "pasted-photo.avif",
            _ => return None,
        };
        Some((file, name))
    })
}

#[cfg(target_arch = "wasm32")]
pub async fn read_browser(
    file: web_sys::File,
    name: &'static str,
    limit: u64,
) -> Result<PickedFile, String> {
    if file.size() > limit as f64 {
        return Err(too_large(limit));
    }
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| "Could not read the pasted photo.".to_owned())?;
    let bytes = js_sys::Uint8Array::new(&buffer);
    if u64::from(bytes.length()) > limit {
        return Err(too_large(limit));
    }
    Ok(PickedFile {
        name: name.into(),
        bytes: bytes.to_vec(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn is_paste_shortcut(event: &dioxus::prelude::KeyboardEvent) -> bool {
    use dioxus::prelude::{Key, Modifiers, ModifiersInteraction};

    let modifiers = event.modifiers();
    let action = if cfg!(target_os = "macos") {
        modifiers.meta() || modifiers.contains(Modifiers::SUPER)
    } else {
        modifiers.ctrl()
    };
    !modifiers.alt()
        && !event.is_auto_repeating()
        && match event.key() {
            Key::Character(key) => action && key.eq_ignore_ascii_case("v"),
            Key::Paste => true,
            _ => false,
        }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn read_desktop(limit: u64) -> Result<Option<PickedFile>, String> {
    // A text clipboard (or one that is temporarily unavailable) stays with the
    // renderer's normal text paste handling.
    let Ok(photo) = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_image())
    else {
        return Ok(None);
    };
    encode_photo(photo, limit).map(Some)
}

#[cfg(not(target_arch = "wasm32"))]
fn encode_photo(photo: arboard::ImageData<'_>, limit: u64) -> Result<PickedFile, String> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use std::io;

    // Bound encoding work even when a very large bitmap compresses well.
    const MAX_PIXELS: usize = 40_000_000;
    if photo
        .width
        .checked_mul(photo.height)
        .is_none_or(|pixels| pixels > MAX_PIXELS)
    {
        return Err("The pasted photo is too large to process.".into());
    }

    if photo.width == 0 || photo.height == 0 || photo.bytes.len() != photo.width * photo.height * 4
    {
        return Err("The clipboard contains an invalid photo.".into());
    }

    struct PngBuffer {
        bytes: Vec<u8>,
        limit: u64,
        exceeded: bool,
    }
    impl io::Write for PngBuffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() as u64 > self.limit - self.bytes.len() as u64 {
                self.exceeded = true;
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut output = PngBuffer {
        bytes: Vec::new(),
        limit,
        exceeded: false,
    };
    let result = PngEncoder::new(&mut output).write_image(
        &photo.bytes,
        photo.width as u32,
        photo.height as u32,
        ExtendedColorType::Rgba8,
    );
    if output.exceeded {
        return Err(too_large(limit));
    }
    result.map_err(|_| "Could not encode the pasted photo.".to_owned())?;
    Ok(PickedFile {
        name: "pasted-photo.png".into(),
        bytes: output.bytes,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn encodes_clipboard_photo_as_png_only_within_the_attachment_limit() {
    let photo = arboard::ImageData {
        width: 1,
        height: 1,
        bytes: std::borrow::Cow::Borrowed(&[0, 0, 0, 255]),
    };
    let picked = encode_photo(photo.clone(), 1024).unwrap();
    assert_eq!(picked.name, "pasted-photo.png");
    assert!(picked.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(
        encode_photo(photo, 8).err().as_deref(),
        Some("Choose a file up to 8 bytes.")
    );
}
