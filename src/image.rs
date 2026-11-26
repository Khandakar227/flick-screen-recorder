//! RGBA images: crop and fast PNG encode.

use crate::geometry::PxRect;
use std::fmt;

/// Tightly packed 8-bit RGBA; stride is `width * 4`.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ImageError {
    Encode(String),
    OutOfBounds,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::Encode(e) => write!(f, "couldn't encode the screenshot: {e}"),
            ImageError::OutOfBounds => write!(f, "the selection is outside the screenshot"),
        }
    }
}

/// Copies the pixels inside `r`; `r` must lie fully inside the image.
pub fn crop(img: &RgbaImage, r: PxRect) -> Result<RgbaImage, ImageError> {
    let fits =
        |start: u32, len: u32, max: u32| start.checked_add(len).is_some_and(|end| end <= max);
    if r.w == 0 || r.h == 0 || !fits(r.x, r.w, img.width) || !fits(r.y, r.h, img.height) {
        return Err(ImageError::OutOfBounds);
    }
    let stride = img.width as usize * 4;
    let row_len = r.w as usize * 4;
    let mut data = Vec::with_capacity(row_len * r.h as usize);
    for y in r.y..r.y + r.h {
        let start = y as usize * stride + r.x as usize * 4;
        data.extend_from_slice(&img.data[start..start + row_len]);
    }
    Ok(RgbaImage {
        width: r.w,
        height: r.h,
        data,
    })
}

pub fn encode_png_fast(img: &RgbaImage) -> Result<Vec<u8>, ImageError> {
    let err = |e: png::EncodingError| ImageError::Encode(e.to_string());
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().map_err(err)?;
        writer.write_image_data(&img.data).map_err(err)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::PxRect;

    fn checker(w: u32, h: u32) -> RgbaImage {
        let mut d = Vec::new();
        for y in 0..h {
            for x in 0..w {
                d.extend_from_slice(&[x as u8, y as u8, 0, 255]);
            }
        }
        RgbaImage {
            width: w,
            height: h,
            data: d,
        }
    }

    /// Decodes an 8-bit RGBA PNG, as written by `encode_png_fast`.
    fn decode_rgba(bytes: &[u8]) -> RgbaImage {
        let mut reader = png::Decoder::new(bytes).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        buf.truncate(info.buffer_size());
        RgbaImage {
            width: info.width,
            height: info.height,
            data: buf,
        }
    }

    #[test]
    fn png_roundtrip() {
        let img = checker(64, 32);
        assert_eq!(decode_rgba(&encode_png_fast(&img).unwrap()), img);
    }

    #[test]
    fn crop_copies_the_right_pixels() {
        let c = crop(
            &checker(64, 32),
            PxRect {
                x: 10,
                y: 5,
                w: 3,
                h: 2,
            },
        )
        .unwrap();
        assert_eq!((c.width, c.height), (3, 2));
        assert_eq!(&c.data[0..4], &[10, 5, 0, 255]);
        assert_eq!(&c.data[20..24], &[12, 6, 0, 255]);
    }

    #[test]
    fn crop_outside_is_error() {
        assert!(crop(
            &checker(64, 32),
            PxRect {
                x: 60,
                y: 0,
                w: 10,
                h: 1
            }
        )
        .is_err());
    }

    #[test]
    #[ignore]
    fn encode_1080p_under_100ms() {
        let img = checker(1920, 1080);
        let t = std::time::Instant::now();
        encode_png_fast(&img).unwrap();
        assert!(t.elapsed().as_millis() < 100, "took {:?}", t.elapsed());
    }
}
