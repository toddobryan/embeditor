//! Recognizing image files.

/// What an image file says about itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub mime: &'static str,
    /// In the file's pixels.
    pub width: u32,
    pub height: u32,
}

/// `None` if it isn't one of the kinds that both Racket and browsers know.
pub fn recognize(bytes: &[u8]) -> Option<Picture> {
    let le16 = |at: usize| Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?) as u32);
    let be16 = |at: usize| Some(u16::from_be_bytes(*bytes.get(at..)?.first_chunk()?) as u32);
    let (mime, width, height) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let be32 = |at: usize| Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?));
        ("image/png", be32(16)?, be32(20)?)
    } else if bytes.starts_with(b"GIF8") {
        ("image/gif", le16(6)?, le16(8)?)
    } else if bytes.starts_with(b"BM") {
        let le32 = |at: usize| Some(i32::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
        // The height is negative if the rows run from the top down.
        (
            "image/bmp",
            le32(18)?.unsigned_abs(),
            le32(22)?.unsigned_abs(),
        )
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        loop {
            let marker = *bytes.get(at + 1)?;
            match marker {
                0xFF => at += 1, // padding
                // The frame header, which has the size.
                0xC0..=0xCF if ![0xC4, 0xC8, 0xCC].contains(&marker) => {
                    break ("image/jpeg", be16(at + 7)?, be16(at + 5)?);
                }
                _ => at += 2 + be16(at + 2)? as usize,
            }
        }
    } else {
        return None;
    };
    Some(Picture {
        mime,
        width,
        height,
    })
}

/// A PNG of pixels given as alpha, red, green, and blue bytes. `None` if the
/// sizes don't match.
pub fn from_argb(argb: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let size = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if size == 0 || argb.len() != size {
        return None;
    }
    let pixels = argb
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[1], p[2], p[3], p[0]]);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels.collect::<Vec<_>>()).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let png = from_argb(&[255; 24], 3, 2).unwrap();
        let jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xff\xc2\0\x11\x08\0\x05\0\x07";
        let mut bmp = b"BM".to_vec();
        bmp.resize(18, 0);
        bmp.extend([4, 0, 0, 0, 0xFE, 0xFF, 0xFF, 0xFF]);
        for (bytes, mime, width, height) in [
            (&*png, "image/png", 3, 2),
            (b"GIF89a\x01\x01\x02\0", "image/gif", 257, 2),
            (jpeg, "image/jpeg", 7, 5),
            (&*bmp, "image/bmp", 4, 2),
        ] {
            assert_eq!(
                recognize(bytes),
                Some(Picture {
                    mime,
                    width,
                    height
                })
            );
            for n in 0..10 {
                assert_eq!(recognize(&bytes[..n]), None);
            }
        }
    }
}
