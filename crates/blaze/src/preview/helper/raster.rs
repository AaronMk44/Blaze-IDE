//! PNG, JPEG, GIF, WebP, BMP and ICO images.

use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::preview::protocol::Info;
use crate::preview::{Rgba, fit_long_side};

/// Bigger images aren't decoded: a 50-megapixel photo already needs 200 MB for a moment.
pub const MAX_PIXELS: u64 = 50_000_000;
/// Most memory one decode may ask for.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;

/// Size (after turning it upright) and format.
pub fn inspect(bytes: &[u8]) -> Result<Info, String> {
    let (format, mut decoder) = open(bytes)?;
    let (width, height) = upright(decoder.dimensions(), orientation(&mut decoder));
    Ok(Info::Image {
        width,
        height,
        format: format_name(format),
    })
}

/// Decoded, turned upright and shrunk so the long side is at most `long_side`. Never
/// enlarged; GIF and WebP give their first frame.
pub fn draw(bytes: &[u8], long_side: u32) -> Result<Rgba, String> {
    let (_, mut decoder) = open(bytes)?;
    let (width, height) = decoder.dimensions();
    let pixels = width as u64 * height as u64;
    if pixels > MAX_PIXELS {
        return Err(format!(
            "This image is too large to show ({} megapixels).",
            pixels.div_ceil(1_000_000)
        ));
    }
    let turn = orientation(&mut decoder);
    let mut image = DynamicImage::from_decoder(decoder).map_err(cant_show)?;
    image.apply_orientation(turn);
    let (w, h) = fit_long_side(image.width(), image.height(), long_side);
    if (w, h) != (image.width(), image.height()) {
        image = image.thumbnail_exact(w, h);
    }
    let rgba = image.to_rgba8();
    Ok(Rgba {
        width: rgba.width(),
        height: rgba.height(),
        pixels: rgba.into_raw(),
    })
}

fn open(bytes: &[u8]) -> Result<(ImageFormat, impl ImageDecoder + '_), String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(cant_show)?;
    let format = reader
        .format()
        .ok_or("Couldn't show this image: not a format Blaze knows.")?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(cant_show)?;
    Ok((format, decoder))
}

fn orientation(decoder: &mut impl ImageDecoder) -> Orientation {
    decoder.orientation().unwrap_or(Orientation::NoTransforms)
}

/// Width and height once `turn` is applied.
fn upright((width, height): (u32, u32), turn: Orientation) -> (u32, u32) {
    match turn {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

fn format_name(format: ImageFormat) -> String {
    match format {
        ImageFormat::Png => "PNG".into(),
        ImageFormat::Jpeg => "JPEG".into(),
        ImageFormat::Gif => "GIF".into(),
        ImageFormat::WebP => "WebP".into(),
        ImageFormat::Bmp => "BMP".into(),
        ImageFormat::Ico => "ICO".into(),
        other => format!("{other:?}").to_uppercase(),
    }
}

fn cant_show(e: impl std::fmt::Display) -> String {
    format!("Couldn't show this image: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba as Px, RgbaImage};
    use std::io::Cursor;

    fn encode(img: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        match format {
            ImageFormat::Jpeg => image::DynamicImage::ImageRgba8(img.clone())
                .to_rgb8()
                .write_to(&mut Cursor::new(&mut out), format)
                .unwrap(),
            _ => img.write_to(&mut Cursor::new(&mut out), format).unwrap(),
        }
        out
    }

    fn red(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Px([255, 0, 0, 255]))
    }

    fn image_info(info: Info) -> (u32, u32, String) {
        match info {
            Info::Image {
                width,
                height,
                format,
            } => (width, height, format),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_png_reports_its_size_and_format() {
        let png = encode(&red(8, 4), ImageFormat::Png);
        assert_eq!(image_info(inspect(&png).unwrap()), (8, 4, "PNG".into()));
    }

    #[test]
    fn drawing_shrinks_to_the_long_side() {
        let png = encode(&red(40, 20), ImageFormat::Png);
        let out = draw(&png, 10).unwrap();
        assert_eq!((out.width, out.height), (10, 5));
        assert_eq!(out.pixels[..4], [255, 0, 0, 255]);
        assert_eq!(out.pixels.len(), 10 * 5 * 4);
    }

    #[test]
    fn drawing_never_grows_an_image() {
        let png = encode(&red(8, 4), ImageFormat::Png);
        let out = draw(&png, 512).unwrap();
        assert_eq!((out.width, out.height), (8, 4));
    }

    #[test]
    fn transparent_pixels_stay_transparent() {
        let mut img = red(4, 4);
        img.put_pixel(0, 0, Px([0, 0, 0, 0]));
        let out = draw(&encode(&img, ImageFormat::Png), 512).unwrap();
        assert_eq!(out.pixels[3], 0);
        assert_eq!(out.pixels[7], 255);
    }

    #[test]
    fn a_photo_turned_by_exif_comes_out_upright() {
        let jpeg = encode(&red(8, 4), ImageFormat::Jpeg);
        // APP1 with EXIF orientation 6 ("turn 90° clockwise"), right after FF D8.
        let app1: [u8; 36] = [
            0xFF, 0xE1, 0x00, 0x22, 0x45, 0x78, 0x69, 0x66, 0x00, 0x00, 0x4D, 0x4D, 0x00, 0x2A,
            0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01,
            0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let mut turned = jpeg[..2].to_vec();
        turned.extend_from_slice(&app1);
        turned.extend_from_slice(&jpeg[2..]);
        assert_eq!(image_info(inspect(&turned).unwrap()), (4, 8, "JPEG".into()));
        let out = draw(&turned, 512).unwrap();
        assert_eq!((out.width, out.height), (4, 8));
    }

    #[test]
    fn a_huge_image_is_refused_before_decoding() {
        // A BMP header for 10000 × 10000 at 24 bits, with no pixel data after it.
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(54u32 + 300_000_000).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&10_000i32.to_le_bytes());
        bmp.extend_from_slice(&10_000i32.to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        assert_eq!(bmp.len(), 54);
        let err = draw(&bmp, 512).unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn broken_bytes_give_an_error_not_a_panic() {
        assert!(draw(b"\x89PNG\r\n\x1a\n garbage", 512).is_err());
        assert!(inspect(b"\x89PNG\r\n\x1a\n garbage").is_err());
    }
}
