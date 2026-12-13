// BITMAPV4HEADER plus explicit bitfields: a plain 32-bit BI_RGB BMP can
// discard alpha in decoders. Negative height keeps the DIB's top-down order.
pub(crate) fn encode(width: u32, height: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    const OFFSET: u32 = 14 + 108;
    let width = i32::try_from(width).ok()?;
    let height = i32::try_from(height).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = (width as u32).checked_mul(height as u32)?.checked_mul(4)?;
    if bgra.len() != pixels as usize {
        return None;
    }
    let file_size = OFFSET.checked_add(pixels)?;
    let mut bmp = Vec::with_capacity(file_size as usize);
    bmp.extend_from_slice(b"BM");
    for value in [file_size, 0, OFFSET, 108, width as u32, (-height) as u32] {
        bmp.extend_from_slice(&value.to_le_bytes());
    }
    bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
    bmp.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    for value in [
        3u32, pixels, 0, 0, 0, 0, 0x00ff0000, 0x0000ff00, 0x000000ff, 0xff000000, 0x73524742,
    ] {
        bmp.extend_from_slice(&value.to_le_bytes());
    }
    bmp.resize(OFFSET as usize, 0);
    bmp.extend_from_slice(bgra);
    Some(bmp)
}

pub(crate) fn recover_alpha(black: &mut [u8], white: &[u8]) {
    // Compositing over black gives premultiplied colors; the change over
    // white is the uncovered background. This also works for old mask-only icons.
    let (black, _) = black.as_chunks_mut::<4>();
    let (white, _) = white.as_chunks::<4>();
    for (black, white) in black.iter_mut().zip(white) {
        let uncovered = (0..3)
            .map(|i| white[i].saturating_sub(black[i]))
            .max()
            .unwrap_or(0);
        let alpha = u16::from(255 - uncovered);
        black[3] = alpha as u8;
        for channel in &mut black[..3] {
            *channel = (u16::from(*channel) * 255 + alpha / 2)
                .checked_div(alpha)
                .unwrap_or(0)
                .min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_top_down_bgra_with_explicit_channel_masks() {
        let pixels = [0x11, 0x22, 0x33, 0x80, 0xab, 0xcd, 0xef, 0x00];
        let bmp = encode(1, 2, &pixels).unwrap();
        let u32_at = |offset| u32::from_le_bytes(bmp[offset..offset + 4].try_into().unwrap());
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32_at(2) as usize, bmp.len());
        let offset = u32_at(10) as usize;
        assert_eq!(offset, 122);
        assert_eq!(u32_at(14), 108);
        assert_eq!(u32_at(18), 1);
        assert_eq!(u32_at(22) as i32, -2);
        assert_eq!(&bmp[26..30], &[1, 0, 32, 0]);
        assert_eq!(u32_at(30), 3);
        assert_eq!(u32_at(34), 8);
        assert_eq!(u32_at(54), 0x00ff0000);
        assert_eq!(u32_at(58), 0x0000ff00);
        assert_eq!(u32_at(62), 0x000000ff);
        assert_eq!(u32_at(66), 0xff000000);
        assert_eq!(&bmp[offset..], &pixels);
    }

    #[test]
    fn recovers_alpha_from_color_and_legacy_mask_composites() {
        let mut black = [32, 64, 128, 0, 0, 0, 0, 0, 4, 17, 81, 0];
        let white = [159, 191, 255, 0, 255, 255, 255, 0, 4, 17, 81, 0];
        recover_alpha(&mut black, &white);
        assert_eq!(black, [64, 128, 255, 128, 0, 0, 0, 0, 4, 17, 81, 255]);
    }

    #[test]
    fn rejects_invalid_dimensions_and_lengths() {
        assert_eq!(encode(0, 2, &[]), None);
        assert_eq!(encode(2, 0, &[]), None);
        assert_eq!(encode(1, 2, &[0; 4]), None);
        assert_eq!(encode(u32::MAX, u32::MAX, &[]), None);
    }
}
