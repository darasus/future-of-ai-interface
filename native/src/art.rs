use base64::prelude::*;
use gpui::{Image, ImageFormat, RenderImage};
use image::{Frame, Rgba, RgbaImage};
use std::sync::Arc;

pub fn picture(url: &str) -> Option<Arc<Image>> {
    let (header, bytes) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let format = ImageFormat::from_mime_type(header)?;
    Some(Arc::new(Image::from_bytes(
        format,
        BASE64_STANDARD.decode(bytes).ok()?,
    )))
}

// A reusable low-resolution texture for the subtle radial graphite wash.
// The animated pixel grid is painted at device resolution above this.
pub fn backdrop() -> Arc<RenderImage> {
    let pixels = RgbaImage::from_fn(320, 200, |x, y| {
        let d = ((x as f32 - 160.) / 240.)
            .hypot((y as f32 - 70.) / 128.)
            .min(1.);
        let shade = (8. + 9. * (1. - d)).round() as u8;
        Rgba([shade + u8::from(d < 0.44), shade, shade, 255])
    });
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}
