//! Clan crest BMP-to-DXT1-DDS texture encoder.

use crate::js_round;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
}

#[inline]
fn rgb565(color: Rgb) -> u16 {
    ((u16::from(color.r) >> 3) << 11)
        | ((u16::from(color.g) >> 2) << 5)
        | (u16::from(color.b) >> 3)
}

#[inline]
fn color565(value: u16) -> Rgb {
    let r = (value >> 11) & 0x1f;
    let g = (value >> 5) & 0x3f;
    let b = value & 0x1f;
    Rgb {
        r: ((r << 3) | (r >> 2)) as u8,
        g: ((g << 2) | (g >> 4)) as u8,
        b: ((b << 3) | (b >> 2)) as u8,
    }
}

#[inline]
fn color_distance(left: Rgb, right: Rgb) -> i32 {
    let red = i32::from(left.r) - i32::from(right.r);
    let green = i32::from(left.g) - i32::from(right.g);
    let blue = i32::from(left.b) - i32::from(right.b);
    (red * red) + (green * green) + (blue * blue)
}

#[inline]
fn dxt_palette(first: u16, second: u16) -> [Rgb; 4] {
    let c0 = color565(first);
    let c1 = color565(second);
    let c2 = Rgb {
        r: js_round(((2 * i32::from(c0.r) + i32::from(c1.r)) as f64) / 3.0) as u8,
        g: js_round(((2 * i32::from(c0.g) + i32::from(c1.g)) as f64) / 3.0) as u8,
        b: js_round(((2 * i32::from(c0.b) + i32::from(c1.b)) as f64) / 3.0) as u8,
    };
    let c3 = Rgb {
        r: js_round(((i32::from(c0.r) + 2 * i32::from(c1.r)) as f64) / 3.0) as u8,
        g: js_round(((i32::from(c0.g) + 2 * i32::from(c1.g)) as f64) / 3.0) as u8,
        b: js_round(((i32::from(c0.b) + 2 * i32::from(c1.b)) as f64) / 3.0) as u8,
    };
    [c0, c1, c2, c3]
}

pub fn encode_dxt1_block(colors: &[Rgb; 16], target: &mut [u8]) {
    let mut quantized = [Rgb::BLACK; 16];
    for (i, &c) in colors.iter().enumerate() {
        quantized[i] = color565(rgb565(c));
    }

    let mut first_index = 0usize;
    let mut second_index = 0usize;
    let mut greatest_distance = -1i32;
    for left in 0..16 {
        for right in (left + 1)..16 {
            let distance = color_distance(quantized[left], quantized[right]);
            if distance > greatest_distance {
                greatest_distance = distance;
                first_index = left;
                second_index = right;
            }
        }
    }

    let mut first = rgb565(quantized[first_index]);
    let mut second = rgb565(quantized[second_index]);
    if first < second {
        std::mem::swap(&mut first, &mut second);
    }
    let palette = dxt_palette(first, second);
    let mut indices = 0u32;
    for (index, &color) in colors.iter().enumerate() {
        let mut selected = 0u32;
        let mut nearest = i32::MAX;
        for (candidate_index, &candidate) in palette.iter().enumerate() {
            let distance = color_distance(color, candidate);
            if distance < nearest {
                nearest = distance;
                selected = candidate_index as u32;
            }
        }
        indices |= selected << (index * 2);
    }

    target[0..2].copy_from_slice(&first.to_le_bytes());
    target[2..4].copy_from_slice(&second.to_le_bytes());
    target[4..8].copy_from_slice(&indices.to_le_bytes());
}

pub fn write_dxt1_header(buf: &mut [u8], width: u32, height: u32, linear_size: u32) {
    buf[0..4].copy_from_slice(b"DDS ");
    buf[4..8].copy_from_slice(&124u32.to_le_bytes());
    buf[8..12].copy_from_slice(&0x0a1007u32.to_le_bytes());
    buf[12..16].copy_from_slice(&height.to_le_bytes());
    buf[16..20].copy_from_slice(&width.to_le_bytes());
    buf[20..24].copy_from_slice(&linear_size.to_le_bytes());
    buf[76..80].copy_from_slice(&32u32.to_le_bytes());
    buf[80..84].copy_from_slice(&4u32.to_le_bytes());
    buf[84..88].copy_from_slice(b"DXT1");
    buf[108..112].copy_from_slice(&0x1000u32.to_le_bytes());
}

/// Converts an uncompressed 8-bit paletted BMP image into a DXT1 DDS buffer,
/// padding dimensions up to powers of two. Returns `None` if `source` is not
/// a supported 8-bit BMP (callers return the original buffer unchanged).
pub fn bmp_to_dxt1_dds(source: &[u8]) -> Option<Vec<u8>> {
    if source.len() < 54 || &source[0..2] != b"BM" {
        return None;
    }

    let dib_size = u32::from_le_bytes([source[14], source[15], source[16], source[17]]) as usize;
    let pixel_offset = u32::from_le_bytes([source[10], source[11], source[12], source[13]]) as usize;
    let width_i32 = i32::from_le_bytes([source[18], source[19], source[20], source[21]]);
    let signed_height = i32::from_le_bytes([source[22], source[23], source[24], source[25]]);
    let height_u64 = i64::from(signed_height).unsigned_abs();
    let bits_per_pixel = u16::from_le_bytes([source[28], source[29]]);
    let compression = u32::from_le_bytes([source[30], source[31], source[32], source[33]]);

    if dib_size != 40 || width_i32 <= 0 || height_u64 == 0 {
        return None;
    }
    let width = width_i32 as usize;
    if width % 4 != 0 || height_u64 % 4 != 0 || height_u64 > (usize::MAX as u64) {
        return None;
    }
    let height = height_u64 as usize;
    let palette_offset = 14usize + dib_size;
    if bits_per_pixel != 8
        || compression != 0
        || pixel_offset < palette_offset
        || pixel_offset > source.len()
    {
        return None;
    }

    let row_stride = width.div_ceil(4).checked_mul(4)?;
    let pixel_bytes = row_stride.checked_mul(height)?;
    let pixel_end = pixel_offset.checked_add(pixel_bytes)?;
    if source.len() < pixel_end {
        return None;
    }

    let texture_width = width.checked_next_power_of_two()?;
    let texture_height = height.checked_next_power_of_two()?;
    let tex_w_u32 = u32::try_from(texture_width).ok()?;
    let tex_h_u32 = u32::try_from(texture_height).ok()?;
    let dxt_bytes = texture_width.checked_mul(texture_height)? / 2;
    let linear_size = u32::try_from(dxt_bytes).ok()?;
    let total_bytes = 128usize.checked_add(dxt_bytes)?;
    let top_padding = texture_height - height;

    let mut result = vec![0u8; total_bytes];
    write_dxt1_header(&mut result, tex_w_u32, tex_h_u32, linear_size);

    let mut output_offset = 128usize;
    for block_y in (0..texture_height).step_by(4) {
        for block_x in (0..texture_width).step_by(4) {
            let mut colors = [Rgb::BLACK; 16];
            let mut idx = 0usize;
            for y in 0..4 {
                let image_y = block_y + y;
                for x in 0..4 {
                    let image_x = block_x + x;
                    if image_x >= width || image_y < top_padding || image_y - top_padding >= height
                    {
                        colors[idx] = Rgb::BLACK;
                    } else {
                        let source_image_y = image_y - top_padding;
                        let source_y = if signed_height > 0 {
                            height - 1 - source_image_y
                        } else {
                            source_image_y
                        };
                        let palette_index =
                            source[pixel_offset + (source_y * row_stride) + block_x + x] as usize;
                        let color_offset = palette_offset + (palette_index * 4);
                        colors[idx] = if color_offset + 2 < pixel_offset {
                            Rgb {
                                r: source[color_offset + 2],
                                g: source[color_offset + 1],
                                b: source[color_offset],
                            }
                        } else {
                            Rgb::BLACK
                        };
                    }
                    idx += 1;
                }
            }
            encode_dxt1_block(&colors, &mut result[output_offset..output_offset + 8]);
            output_offset += 8;
        }
    }

    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_8bit_bmp(width: i32, height: i32, palette_rgb: &[(u8, u8, u8)], pixels: &[u8]) -> Vec<u8> {
        let h_abs = height.unsigned_abs() as usize;
        let w_abs = width.unsigned_abs() as usize;
        let row_stride = w_abs.div_ceil(4) * 4;
        let palette_len = palette_rgb.len() * 4;
        let pixel_offset = 54 + palette_len;
        let total_len = pixel_offset + row_stride * h_abs;
        let mut bmp = vec![0u8; total_len];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&(total_len as u32).to_le_bytes());
        bmp[10..14].copy_from_slice(&(pixel_offset as u32).to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&width.to_le_bytes());
        bmp[22..26].copy_from_slice(&height.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&8u16.to_le_bytes());
        for (i, &(r, g, b)) in palette_rgb.iter().enumerate() {
            let off = 54 + i * 4;
            bmp[off] = b;
            bmp[off + 1] = g;
            bmp[off + 2] = r;
        }
        for y in 0..h_abs {
            for x in 0..w_abs {
                bmp[pixel_offset + y * row_stride + x] = pixels[y * w_abs + x];
            }
        }
        bmp
    }

    #[test]
    fn test_bmp_to_dxt1_dds_padding_and_invalid() {
        assert!(bmp_to_dxt1_dds(b"short").is_none());
        let bad_dims = make_8bit_bmp(15, 12, &[(0, 0, 0)], &vec![0u8; 15 * 12]);
        assert!(bmp_to_dxt1_dds(&bad_dims).is_none());

        let palette = [(255, 255, 255), (0, 0, 255)];
        let mut pixels = vec![0u8; 16 * 12];
        for (i, p) in pixels.iter_mut().enumerate() {
            *p = (i % 2) as u8;
        }
        let bmp = make_8bit_bmp(16, 12, &palette, &pixels);
        let dds = bmp_to_dxt1_dds(&bmp).expect("valid 16x12 BMP");
        assert_eq!(dds.len(), 256);
        assert_eq!(&dds[0..4], b"DDS ");
        assert_eq!(u32::from_le_bytes(dds[12..16].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(dds[16..20].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(dds[20..24].try_into().unwrap()), 128);
        assert_eq!(&dds[84..88], b"DXT1");
        // Top padding row (block_y = 0) should be pure black (0x0000, 0x0000)
        assert_eq!(&dds[128..132], &[0, 0, 0, 0]);
        // Row starting at y=4 (block_y=4) contains pixels -> white (0xffff) and blue (0x001f)
        let block_off = 128 + 4 * 8;
        let c0 = u16::from_le_bytes(dds[block_off..block_off + 2].try_into().unwrap());
        let c1 = u16::from_le_bytes(dds[block_off + 2..block_off + 4].try_into().unwrap());
        assert_eq!(c0, 0xffff);
        assert_eq!(c1, 0x001f);
    }

    #[test]
    fn test_bmp_to_dxt1_dds_overflow_dimensions_rejected() {
        let mut huge_bmp = vec![0u8; 54];
        huge_bmp[0..2].copy_from_slice(b"BM");
        huge_bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        huge_bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        huge_bmp[18..22].copy_from_slice(&(65536i32).to_le_bytes());
        huge_bmp[22..26].copy_from_slice(&(65536i32).to_le_bytes());
        huge_bmp[28..30].copy_from_slice(&8u16.to_le_bytes());
        assert!(bmp_to_dxt1_dds(&huge_bmp).is_none());

        huge_bmp[18..22].copy_from_slice(&(1i32 << 20).to_le_bytes());
        huge_bmp[22..26].copy_from_slice(&(1i32 << 20).to_le_bytes());
        assert!(bmp_to_dxt1_dds(&huge_bmp).is_none());
    }
}
