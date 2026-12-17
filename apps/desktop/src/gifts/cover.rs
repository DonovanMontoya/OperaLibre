use anyhow::{Context, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use std::io::Cursor;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Thumbnail {
    mime_type: String,
    data_base64: String,
    width: u32,
    height: u32,
}

fn decode(bytes: &[u8], side: u32, max_pixels: u64) -> anyhow::Result<image::DynamicImage> {
    let format = image::guess_format(bytes)?;
    ensure!(matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
    ));
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    ensure!(
        (1..=side).contains(&width)
            && (1..=side).contains(&height)
            && u64::from(width) * u64::from(height) <= max_pixels
            && decoder.total_bytes() <= 32 * 1024 * 1024
    );
    Ok(image::DynamicImage::from_decoder(decoder)?)
}

impl Thumbnail {
    pub(super) fn bytes(&self) -> anyhow::Result<Vec<u8>> {
        ensure!(self.data_base64.len() <= 43692);
        let bytes = STANDARD.decode(&self.data_base64)?;
        ensure!(
            bytes.len() <= 32 * 1024
                && matches!(self.mime_type.as_str(), "image/jpeg" | "image/png")
                && image::guess_format(&bytes)?.to_mime_type() == self.mime_type
        );
        let img = decode(&bytes, 256, 65536)?;
        ensure!(img.width() == self.width && img.height() == self.height);
        Ok(bytes)
    }
}

pub(super) fn local(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let img = decode(bytes, 4096, 4_000_000)?;
    let mut out = Cursor::new(Vec::new());
    img.thumbnail(1024, 1024)
        .write_to(&mut out, ImageFormat::Png)
        .context("Cover encoding")?;
    Ok(out.into_inner())
}
