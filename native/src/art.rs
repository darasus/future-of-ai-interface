use base64::prelude::*;
use gpui::{Image, ImageFormat};
use std::sync::Arc;

pub fn picture(url: &str) -> Option<Arc<Image>> {
    let (header, bytes) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let format = ImageFormat::from_mime_type(header)?;
    Some(Arc::new(Image::from_bytes(
        format,
        BASE64_STANDARD.decode(bytes).ok()?,
    )))
}
