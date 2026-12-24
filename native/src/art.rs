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

// GPUI textures use BGRA. Dither the dark falloff to avoid visible bands.
pub fn backdrop() -> Arc<RenderImage> {
    let pixels = RgbaImage::from_fn(800, 500, |x, y| {
        let d = ((x as f32 - 400.) / 355.).hypot((y as f32 - 150.) / 260.);
        let glow = (-d * d * 2.).exp();
        let noise = ((x * 733 + y * 97 + x * y * 31) % 101) as f32 / 101.;
        let channel = |base: f32, delta: f32| (base + glow * delta + noise) as u8;
        Rgba([channel(17., 12.), channel(11., 7.), channel(7., 2.), 255])
    });
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}
