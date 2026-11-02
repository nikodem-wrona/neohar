//! The images of a prompt. The core reads the type from the bytes, not from the client, keeps each
//! image in the blob store so that the chat can show it (`nh://blob/<hash>`), and sends it to
//! Hermes as an ACP `image` block.

use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use nh_proto::api::calls::hermes::HermesImageInput;
use serde_json::{Value, json};

use crate::{error::RpcError, runtime::Inner};

/// The most images in one prompt.
pub(crate) const MAX_IMAGES: usize = 10;
/// The most bytes of one image. Model providers refuse larger images.
pub(crate) const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// An image that the store keeps, with its bytes in base64 for Hermes.
#[derive(Clone, Debug)]
pub(crate) struct Image {
    pub hash: String,
    pub mime: &'static str,
    pub data: String,
}

impl Image {
    /// The ACP content block.
    pub fn block(&self) -> Value {
        json!({ "type": "image", "mimeType": self.mime, "data": self.data })
    }
}

/// The type of an image from its first bytes: PNG, JPEG, GIF or WebP. Other bytes are `None`.
pub(crate) fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Checks the images of a prompt, and puts the new ones in the blob store.
pub(crate) async fn resolve(
    inner: &Arc<Inner>,
    inputs: Vec<HermesImageInput>,
) -> Result<Vec<Image>, RpcError> {
    if inputs.len() > MAX_IMAGES {
        return Err(RpcError::invalid_params(format!(
            "a prompt has at most {MAX_IMAGES} images"
        )));
    }
    let mut images = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.into_iter().enumerate() {
        let number = index + 1;
        let bytes = match (input.data, input.hash) {
            (Some(data), None) => {
                // A data URL is also good: the part after the comma is the base64.
                let data = data.split_once(',').map_or(data.as_str(), |(_, rest)| rest);
                STANDARD.decode(data.trim()).map_err(|_| {
                    RpcError::invalid_params(format!("image {number} is not base64"))
                })?
            }
            (None, Some(hash)) => {
                let found = inner
                    .factory
                    .persist
                    .run(move |store| store.get_blob(&hash))
                    .await;
                match found {
                    Ok(Some(bytes)) => bytes,
                    // A name that is not a hash cannot name a blob.
                    Ok(None)
                    | Err(crate::error::CoreError::Store(nh_store::StoreError::BadValue(_))) => {
                        return Err(RpcError::new(
                            nh_proto::api::envelope::ErrorCode::NotFound,
                            format!("image {number} is not in the blob store"),
                        ));
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            _ => {
                return Err(RpcError::invalid_params(format!(
                    "image {number} needs data or hash, not both"
                )));
            }
        };
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(RpcError::new(
                nh_proto::api::envelope::ErrorCode::TooLarge,
                format!(
                    "image {number} has {} MiB; an image has at most {} MiB",
                    bytes.len().div_ceil(1024 * 1024),
                    MAX_IMAGE_BYTES / (1024 * 1024)
                ),
            ));
        }
        let mime = sniff(&bytes).ok_or_else(|| {
            RpcError::invalid_params(format!(
                "image {number} is not a PNG, JPEG, GIF or WebP image"
            ))
        })?;
        let data = STANDARD.encode(&bytes);
        let hash = inner
            .factory
            .persist
            .run(move |store| store.put_blob(&bytes, mime, crate::persist::now_ms()))
            .await
            .map_err(RpcError::from)?;
        images.push(Image { hash, mime, data });
    }
    Ok(images)
}

#[cfg(test)]
mod tests {
    use super::sniff;

    #[test]
    fn the_type_comes_from_the_first_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a..."), Some("image/gif"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        for other in [&b""[..], b"<svg xmlns=", b"RIFF\0\0\0\0WAVE", b"%PDF-1.7"] {
            assert_eq!(sniff(other), None, "{other:?}");
        }
    }
}
