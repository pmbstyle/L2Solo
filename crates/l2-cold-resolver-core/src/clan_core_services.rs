//! Pure-safe Rust domain kernels for L2Solo clan core services:
//! - `ClanCrestService`: BMP header validation, 8-bit BMP -> DXT1 DDS,
//!   and RGBA -> DXT1 DDS texture encoding.
//! - `ClanContextAssembler`: goal identity/compaction, event history
//!   episode synthesis, learned-constraint aggregation, and clan snapshot stats.

use std::collections::HashMap;

use crate::{f64_cmp_desc, js_max, js_min, js_round};

// ===========================================================================
// 1. ClanCrestService (BMP / RGBA -> DXT1 DDS)
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrestKind {
    Clan,
    Ally,
}

impl CrestKind {
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "clan" => Some(Self::Clan),
            "ally" => Some(Self::Ally),
            _ => None,
        }
    }

    pub fn expected_geometry(self) -> (u32, u32, u32) {
        match self {
            Self::Clan => (16, 12, 8),
            Self::Ally => (8, 12, 8),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BmpHeaderError {
    UnknownKind,
    InvalidBmp,
    UnexpectedGeometry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BmpHeaderInfo {
    pub width: u32,
    pub height: u32,
    pub bits_per_pixel: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RgbaCrestError {
    UnexpectedGeometry,
    UnexpectedPixelBytes,
}

pub fn validate_bmp_header(data: &[u8], kind: &str) -> Result<BmpHeaderInfo, BmpHeaderError> {
    let crest_kind = CrestKind::parse(kind).ok_or(BmpHeaderError::UnknownKind)?;
    if data.len() < 54 || &data[0..2] != b"BM" {
        return Err(BmpHeaderError::InvalidBmp);
    }
    let width_i32 = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
    let height_i32 = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
    let width = width_i32.unsigned_abs();
    let height = height_i32.unsigned_abs();
    let bits_per_pixel = u32::from(u16::from_le_bytes([data[28], data[29]]));
    let (exp_w, exp_h, exp_bpp) = crest_kind.expected_geometry();
    if width != exp_w || height != exp_h || bits_per_pixel != exp_bpp {
        return Err(BmpHeaderError::UnexpectedGeometry);
    }
    Ok(BmpHeaderInfo {
        width,
        height,
        bits_per_pixel,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rgb {
    r: u8,
    g: u8,
    b: u8,
}

impl Rgb {
    const BLACK: Self = Self { r: 0, g: 0, b: 0 };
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

fn encode_dxt1_block(colors: &[Rgb; 16], target: &mut [u8]) {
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

fn write_dxt1_header(buf: &mut [u8], width: u32, height: u32, linear_size: u32) {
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

/// Converts a 16x12 RGBA pixel buffer into a 16x16 DXT1 DDS buffer.
pub fn rgba_to_dxt1_dds(
    source: &[u8],
    width: f64,
    height: f64,
) -> Result<Vec<u8>, RgbaCrestError> {
    if width != 16.0 || height != 12.0 {
        return Err(RgbaCrestError::UnexpectedGeometry);
    }
    let source_width = 16usize;
    let source_height = 12usize;
    if source.len() != source_width * source_height * 4 {
        return Err(RgbaCrestError::UnexpectedPixelBytes);
    }

    let texture_width = 16usize;
    let texture_height = 16usize;
    let top_padding = texture_height - source_height;
    let dxt_bytes = (texture_width * texture_height) / 2;
    let mut result = vec![0u8; 128 + dxt_bytes];
    write_dxt1_header(
        &mut result,
        texture_width as u32,
        texture_height as u32,
        dxt_bytes as u32,
    );

    let mut output_offset = 128usize;
    for block_y in (0..texture_height).step_by(4) {
        for block_x in (0..texture_width).step_by(4) {
            let mut colors = [Rgb::BLACK; 16];
            let mut idx = 0usize;
            for y in 0..4 {
                for x in 0..4 {
                    let image_x = block_x + x;
                    let image_y = block_y + y;
                    if image_x >= source_width
                        || image_y < top_padding
                        || image_y - top_padding >= source_height
                    {
                        colors[idx] = Rgb::BLACK;
                    } else {
                        let source_image_y = image_y - top_padding;
                        let offset = ((source_image_y * source_width) + image_x) * 4;
                        let alpha = f64::from(source[offset + 3]) / 255.0;
                        colors[idx] = Rgb {
                            r: js_round(f64::from(source[offset]) * alpha) as u8,
                            g: js_round(f64::from(source[offset + 1]) * alpha) as u8,
                            b: js_round(f64::from(source[offset + 2]) * alpha) as u8,
                        };
                    }
                    idx += 1;
                }
            }
            encode_dxt1_block(&colors, &mut result[output_offset..output_offset + 8]);
            output_offset += 8;
        }
    }

    Ok(result)
}

// ===========================================================================
// 2. ClanContextAssembler (event history, constraints, goals, snapshot)
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Num(n) => *n != 0.0 && !n.is_nan(),
            Self::Str(s) => !s.is_empty(),
            Self::Array(_) | Self::Object(_) => true,
        }
    }

    fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(entries) => entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_js_string(&self) -> String {
        match self {
            Self::Null => "null".to_string(),
            Self::Bool(true) => "true".to_string(),
            Self::Bool(false) => "false".to_string(),
            Self::Num(n) => format_js_number(*n),
            Self::Str(s) => s.clone(),
            Self::Array(_) => String::new(),
            Self::Object(_) => "[object Object]".to_string(),
        }
    }

    fn to_js_number(&self) -> f64 {
        match self {
            Self::Null | Self::Bool(false) => 0.0,
            Self::Bool(true) => 1.0,
            Self::Num(n) => {
                if n.is_finite() {
                    *n
                } else {
                    0.0
                }
            }
            Self::Str(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    0.0
                } else if let Ok(v) = trimmed.parse::<f64>() {
                    if v.is_finite() {
                        v
                    } else {
                        0.0
                    }
                } else {
                    0.0
                }
            }
            Self::Array(items) if items.is_empty() => 0.0,
            Self::Array(items) if items.len() == 1 => items[0].to_js_number(),
            Self::Array(_) | Self::Object(_) => 0.0,
        }
    }
}

struct JsonParser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Option<JsonValue> {
        if depth > 64 {
            return None;
        }
        self.skip_ws();
        let b = *self.bytes.get(self.pos)?;
        match b {
            b'n' => {
                if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") {
                    self.pos += 4;
                    Some(JsonValue::Null)
                } else {
                    None
                }
            }
            b't' => {
                if self.bytes.get(self.pos..self.pos + 4) == Some(b"true") {
                    self.pos += 4;
                    Some(JsonValue::Bool(true))
                } else {
                    None
                }
            }
            b'f' => {
                if self.bytes.get(self.pos..self.pos + 5) == Some(b"false") {
                    self.pos += 5;
                    Some(JsonValue::Bool(false))
                } else {
                    None
                }
            }
            b'"' => self.parse_string().map(JsonValue::Str),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => None,
        }
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        if self.pos + 4 > self.bytes.len() {
            return None;
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).ok()?;
        let val = u16::from_str_radix(s, 16).ok()?;
        self.pos += 4;
        Some(val)
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let start = self.pos;
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            if self.pos > start {
                out.push_str(&self.input[start..self.pos]);
            }
            if self.pos >= self.bytes.len() {
                return None;
            }
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Some(out);
            }
            if b < 0x20 {
                return None;
            }
            self.pos += 1;
            let esc = *self.bytes.get(self.pos)?;
            self.pos += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{0008}'),
                b'f' => out.push('\u{000C}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let code = self.parse_hex4()?;
                    if (0xD800..=0xDBFF).contains(&code)
                        && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                    {
                        let saved = self.pos;
                        self.pos += 2;
                        if let Some(low) = self.parse_hex4() {
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let combined = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                if let Some(ch) = char::from_u32(combined) {
                                    out.push(ch);
                                    continue;
                                }
                            }
                        }
                        self.pos = saved;
                    }
                    out.push(char::from_u32(u32::from(code)).unwrap_or('\u{FFFD}'));
                }
                _ => return None,
            }
        }
        None
    }

    fn parse_number(&mut self) -> Option<JsonValue> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match self.bytes.get(self.pos) {
            Some(&b'0') => {
                self.pos += 1;
                if matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    return None;
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        let val = s.parse::<f64>().ok()?;
        Some(if val.is_finite() {
            JsonValue::Num(val)
        } else {
            JsonValue::Null
        })
    }

    fn parse_array(&mut self, depth: usize) -> Option<JsonValue> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Some(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&b',') => self.pos += 1,
                Some(&b']') => {
                    self.pos += 1;
                    return Some(JsonValue::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Option<JsonValue> {
        self.pos += 1;
        let mut entries = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Some(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return None;
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            entries.push((key, value));
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&b',') => self.pos += 1,
                Some(&b'}') => {
                    self.pos += 1;
                    return Some(JsonValue::Object(entries));
                }
                _ => return None,
            }
        }
    }
}

pub fn parse_json_str(input: &str) -> Option<JsonValue> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parser = JsonParser::new(trimmed);
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos == parser.bytes.len() {
        Some(val)
    } else {
        None
    }
}

#[inline]
fn format_js_number(n: f64) -> String {
    if !n.is_finite() || n == 0.0 {
        return "0".to_string();
    }
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

#[inline]
fn finite_or_zero(n: f64) -> f64 {
    if n.is_finite() {
        n
    } else {
        0.0
    }
}

#[inline]
fn nz_opt(n: f64) -> Option<f64> {
    let v = finite_or_zero(n);
    if v != 0.0 {
        Some(v)
    } else {
        None
    }
}

#[inline]
fn non_empty_str_opt(s: &str) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GoalTargetInput {
    pub member_id: f64,
    pub member_name: String,
    pub item_id: f64,
    pub item_name: String,
    pub level: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GoalInput {
    pub goal_key: String,
    pub order_id: f64,
    pub goal_type: String,
    pub status: String,
    pub target: Option<GoalTargetInput>,
    pub item_id: f64,
    pub item_name: String,
    pub progress: f64,
    pub required: f64,
    pub plan_kind: String,
    pub plan_reason_code: String,
    pub last_reason_code: String,
    pub catastrophic_failures: f64,
    pub created_at: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GoalEventInput {
    pub event_type: String,
    pub goal_type: String,
    pub order_id: f64,
    pub plan: String,
    pub reason_code: String,
    pub occurred_at: f64,
    pub payload_json: Option<String>,
    pub payload_goal: Option<GoalInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompactTarget {
    pub member_id: Option<f64>,
    pub member_name: Option<String>,
    pub item_id: Option<f64>,
    pub item_name: Option<String>,
    pub level: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompactGoal {
    pub id: String,
    pub goal_type: String,
    pub status: String,
    pub target: Option<CompactTarget>,
    pub progress: f64,
    pub required: f64,
    pub plan: String,
    pub reason: String,
    pub failures: f64,
    pub created_at: Option<f64>,
    pub updated_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalEpisode {
    pub id: String,
    pub goal_type: String,
    pub target: Option<CompactTarget>,
    pub started_at: f64,
    pub updated_at: f64,
    pub progress: f64,
    pub required: f64,
    pub plans: Vec<String>,
    pub reasons: Vec<String>,
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryResult {
    pub current_episode: Option<GoalEpisode>,
    pub previous_goals: Vec<GoalEpisode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LearnedConstraint {
    pub plan: String,
    pub reason: String,
    pub count: u32,
    pub latest_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecentEvent {
    pub event_type: String,
    pub goal: String,
    pub plan: String,
    pub reason: String,
    pub at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanLevelsSummary {
    pub min: f64,
    pub max: f64,
    pub average: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanWarehouseSummary {
    pub adena: f64,
    pub item_stacks: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssembledContextBase {
    pub clan_levels: Option<ClanLevelsSummary>,
    pub warehouse: ClanWarehouseSummary,
    pub current_goal: Option<CompactGoal>,
    pub history: HistoryResult,
    pub learned_constraints: Vec<LearnedConstraint>,
    pub recent_meaningful_events: Vec<RecentEvent>,
}

fn goal_from_json(val: &JsonValue) -> GoalInput {
    let obj = match val {
        JsonValue::Object(_) => val,
        _ => return GoalInput::default(),
    };

    let goal_key = obj
        .get("goalKey")
        .filter(|v| v.is_truthy())
        .map(JsonValue::as_js_string)
        .unwrap_or_default();
    let order_id = obj.get("orderId").map(JsonValue::to_js_number).unwrap_or(0.0);
    let goal_type = obj
        .get("type")
        .filter(|v| v.is_truthy())
        .map(JsonValue::as_js_string)
        .unwrap_or_default();
    let status = obj
        .get("status")
        .filter(|v| v.is_truthy())
        .map(JsonValue::as_js_string)
        .unwrap_or_default();

    let target = obj.get("target").filter(|v| v.is_truthy()).map(|t| GoalTargetInput {
        member_id: t.get("memberId").map(JsonValue::to_js_number).unwrap_or(0.0),
        member_name: t
            .get("memberName")
            .filter(|v| v.is_truthy())
            .map(JsonValue::as_js_string)
            .unwrap_or_default(),
        item_id: t.get("itemId").map(JsonValue::to_js_number).unwrap_or(0.0),
        item_name: t
            .get("itemName")
            .filter(|v| v.is_truthy())
            .map(JsonValue::as_js_string)
            .unwrap_or_default(),
        level: t.get("level").map(JsonValue::to_js_number).unwrap_or(0.0),
    });

    let item_id = obj.get("itemId").map(JsonValue::to_js_number).unwrap_or(0.0);
    let item_name = obj
        .get("itemName")
        .filter(|v| v.is_truthy())
        .map(JsonValue::as_js_string)
        .unwrap_or_default();
    let progress = obj.get("progress").map(JsonValue::to_js_number).unwrap_or(0.0);
    let required = obj.get("required").map(JsonValue::to_js_number).unwrap_or(0.0);

    let (plan_kind, plan_reason_code) = match obj.get("plan") {
        Some(p) if matches!(p, JsonValue::Object(_)) => (
            p.get("kind")
                .filter(|v| v.is_truthy())
                .map(JsonValue::as_js_string)
                .unwrap_or_default(),
            p.get("reasonCode")
                .filter(|v| v.is_truthy())
                .map(JsonValue::as_js_string)
                .unwrap_or_default(),
        ),
        _ => (String::new(), String::new()),
    };

    let last_reason_code = match obj.get("reasonCodes") {
        Some(JsonValue::Array(items)) => items
            .last()
            .filter(|v| v.is_truthy())
            .map(JsonValue::as_js_string)
            .unwrap_or_default(),
        _ => String::new(),
    };

    let catastrophic_failures = obj
        .get("catastrophicFailures")
        .map(JsonValue::to_js_number)
        .unwrap_or(0.0);
    let created_at = obj.get("createdAt").map(JsonValue::to_js_number).unwrap_or(0.0);
    let updated_at = obj.get("updatedAt").map(JsonValue::to_js_number).unwrap_or(0.0);

    GoalInput {
        goal_key,
        order_id,
        goal_type,
        status,
        target,
        item_id,
        item_name,
        progress,
        required,
        plan_kind,
        plan_reason_code,
        last_reason_code,
        catastrophic_failures,
        created_at,
        updated_at,
    }
}

fn goal_identity(goal: &GoalInput, event_order_id: f64, event_goal_type: &str) -> String {
    if !goal.goal_key.is_empty() {
        return goal.goal_key.clone();
    }
    let order_id = if finite_or_zero(goal.order_id) != 0.0 {
        finite_or_zero(goal.order_id)
    } else {
        finite_or_zero(event_order_id)
    };
    if order_id != 0.0 {
        return format!("order:{}", format_js_number(order_id));
    }
    let kind = if !goal.goal_type.is_empty() {
        goal.goal_type.as_str()
    } else if !event_goal_type.is_empty() {
        event_goal_type
    } else {
        "goal"
    };
    let (m_id, i_id, lvl) = match &goal.target {
        Some(t) => (
            finite_or_zero(t.member_id),
            finite_or_zero(t.item_id),
            finite_or_zero(t.level),
        ),
        None => (0.0, 0.0, 0.0),
    };
    format!(
        "{kind}:{}:{}:{}",
        format_js_number(m_id),
        format_js_number(i_id),
        format_js_number(lvl)
    )
}

pub fn compact_goal(goal: Option<&GoalInput>) -> Option<CompactGoal> {
    let g = goal?;
    let reason = if !g.plan_reason_code.is_empty() {
        g.plan_reason_code.clone()
    } else {
        g.last_reason_code.clone()
    };
    Some(CompactGoal {
        id: goal_identity(g, 0.0, ""),
        goal_type: g.goal_type.clone(),
        status: g.status.clone(),
        target: g.target.as_ref().map(|t| CompactTarget {
            member_id: nz_opt(t.member_id),
            member_name: non_empty_str_opt(&t.member_name),
            item_id: nz_opt(t.item_id),
            item_name: non_empty_str_opt(&t.item_name),
            level: nz_opt(t.level),
        }),
        progress: finite_or_zero(g.progress),
        required: finite_or_zero(g.required),
        plan: g.plan_kind.clone(),
        reason,
        failures: finite_or_zero(g.catastrophic_failures),
        created_at: nz_opt(g.created_at),
        updated_at: nz_opt(g.updated_at),
    })
}

fn event_goal(event: &GoalEventInput) -> GoalInput {
    let payload = if let Some(goal) = &event.payload_goal {
        goal.clone()
    } else if let Some(raw) = &event.payload_json {
        parse_json_str(raw)
            .map(|v| goal_from_json(&v))
            .unwrap_or_default()
    } else {
        GoalInput::default()
    };

    if !payload.goal_type.is_empty() && payload.target.is_some() {
        return payload;
    }

    GoalInput {
        goal_key: String::new(),
        order_id: payload.order_id,
        goal_type: event.goal_type.clone(),
        status: String::new(),
        target: Some(GoalTargetInput {
            member_id: 0.0,
            member_name: String::new(),
            item_id: payload.item_id,
            item_name: payload.item_name,
            level: 0.0,
        }),
        item_id: 0.0,
        item_name: String::new(),
        progress: payload.progress,
        required: payload.required,
        plan_kind: event.plan.clone(),
        plan_reason_code: event.reason_code.clone(),
        last_reason_code: String::new(),
        catastrophic_failures: 0.0,
        created_at: 0.0,
        updated_at: event.occurred_at,
    }
}

pub fn history_from_events(
    events: &[GoalEventInput],
    current_goal: Option<&GoalInput>,
) -> HistoryResult {
    let mut episodes: Vec<GoalEpisode> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();

    for event in events.iter().rev() {
        let goal = event_goal(event);
        let key = goal_identity(&goal, event.order_id, &event.goal_type);
        if key.is_empty() || key == "goal:0:0:0" {
            continue;
        }

        let occ = finite_or_zero(event.occurred_at);
        let idx = if let Some(&existing) = by_key.get(&key) {
            existing
        } else {
            let compact = compact_goal(Some(&goal));
            let ep = GoalEpisode {
                id: key.clone(),
                goal_type: if !goal.goal_type.is_empty() {
                    goal.goal_type.clone()
                } else {
                    event.goal_type.clone()
                },
                target: compact.and_then(|c| c.target),
                started_at: occ,
                updated_at: occ,
                progress: finite_or_zero(goal.progress),
                required: finite_or_zero(goal.required),
                plans: Vec::new(),
                reasons: Vec::new(),
                outcome: "active".to_string(),
            };
            let new_idx = episodes.len();
            episodes.push(ep);
            by_key.insert(key, new_idx);
            new_idx
        };

        let ep = &mut episodes[idx];
        ep.started_at = if ep.started_at == 0.0 {
            occ
        } else {
            js_min(ep.started_at, occ)
        };
        ep.updated_at = js_max(ep.updated_at, occ);
        ep.progress = js_max(ep.progress, finite_or_zero(goal.progress));
        ep.required = js_max(ep.required, finite_or_zero(goal.required));

        let plan = if !event.plan.is_empty() {
            event.plan.as_str()
        } else {
            goal.plan_kind.as_str()
        };
        if !plan.is_empty() && !ep.plans.iter().any(|p| p == plan) {
            ep.plans.push(plan.to_string());
        }

        let reason = if !event.reason_code.is_empty() {
            event.reason_code.as_str()
        } else {
            goal.plan_reason_code.as_str()
        };
        if !reason.is_empty() && !ep.reasons.iter().any(|r| r == reason) {
            ep.reasons.push(reason.to_string());
        }

        let et = event.event_type.as_str();
        if et.contains("completed") || et.contains("succeeded") {
            ep.outcome = "completed".to_string();
        } else if et.contains("cancelled") {
            ep.outcome = "cancelled".to_string();
        } else if et.contains("failed") {
            ep.outcome = "failed".to_string();
        } else if et.contains("replanned") || et.contains("advanced") {
            ep.outcome = "replanned".to_string();
        }
    }

    episodes.sort_by(|a, b| f64_cmp_desc(a.updated_at, b.updated_at));

    let current_id = current_goal
        .map(|g| goal_identity(g, 0.0, ""))
        .unwrap_or_else(|| "goal:0:0:0".to_string());

    let current_episode = episodes.iter().find(|e| e.id == current_id).cloned();
    let previous_goals = episodes
        .into_iter()
        .filter(|e| e.id != current_id)
        .take(5)
        .collect();

    HistoryResult {
        current_episode,
        previous_goals,
    }
}

#[inline]
fn is_success_reason(reason: &str) -> bool {
    matches!(
        reason,
        "" | "goal_completed"
            | "party_operation_started"
            | "party_operation_succeeded"
            | "party_reward_applied"
            | "market_item_to_clan_warehouse"
            | "clan_order_delivered"
    )
}

#[inline]
fn has_failure_reason_token(reason: &str) -> bool {
    const TOKENS: &[&str] = &[
        "no_",
        "blocked",
        "not_ready",
        "unavailable",
        "timeout",
        "stale",
        "missing",
        "unreachable",
        "failed",
        "exception",
    ];
    let bytes = reason.as_bytes();
    for i in 0..bytes.len() {
        if i == 0 || bytes[i - 1] == b'_' {
            let tail = &reason[i..];
            if TOKENS.iter().any(|tok| tail.starts_with(tok)) {
                return true;
            }
        }
    }
    false
}

pub fn learned_constraints(events: &[GoalEventInput]) -> Vec<LearnedConstraint> {
    let mut grouped: Vec<LearnedConstraint> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();

    for event in events {
        let reason = event.reason_code.as_str();
        let event_type = event.event_type.as_str();
        let failure_signal = event_type.contains("failed")
            || event_type.contains("cancelled")
            || event_type.contains("blocked")
            || has_failure_reason_token(reason);
        if !failure_signal
            || is_success_reason(reason)
            || reason.contains("succeeded")
            || reason.contains("completed")
        {
            continue;
        }
        let key_plan = if event.plan.is_empty() {
            "unknown"
        } else {
            event.plan.as_str()
        };
        let key = format!("{key_plan}:{reason}");
        let idx = if let Some(&existing) = by_key.get(&key) {
            existing
        } else {
            let new_idx = grouped.len();
            grouped.push(LearnedConstraint {
                plan: event.plan.clone(),
                reason: reason.to_string(),
                count: 0,
                latest_at: 0.0,
            });
            by_key.insert(key, new_idx);
            new_idx
        };
        let entry = &mut grouped[idx];
        entry.count += 1;
        entry.latest_at = js_max(entry.latest_at, finite_or_zero(event.occurred_at));
    }

    grouped.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| f64_cmp_desc(a.latest_at, b.latest_at))
    });
    grouped.truncate(5);
    grouped
}

pub fn recent_events(events: &[GoalEventInput]) -> Vec<RecentEvent> {
    events
        .iter()
        .take(6)
        .map(|e| RecentEvent {
            event_type: e.event_type.clone(),
            goal: e.goal_type.clone(),
            plan: e.plan.clone(),
            reason: e.reason_code.clone(),
            at: finite_or_zero(e.occurred_at),
        })
        .collect()
}

pub fn assemble_context_base(
    events: &[GoalEventInput],
    current_goal: Option<&GoalInput>,
    member_levels: &[f64],
    warehouse_self_ids: &[f64],
    warehouse_amounts: &[f64],
) -> AssembledContextBase {
    let mut min_lvl = f64::INFINITY;
    let mut max_lvl = f64::NEG_INFINITY;
    let mut sum_lvl = 0.0;
    let mut count_lvl = 0usize;
    for &raw_lvl in member_levels {
        let lvl = finite_or_zero(raw_lvl);
        if lvl > 0.0 {
            if lvl < min_lvl {
                min_lvl = lvl;
            }
            if lvl > max_lvl {
                max_lvl = lvl;
            }
            sum_lvl += lvl;
            count_lvl += 1;
        }
    }
    let clan_levels = if count_lvl > 0 {
        Some(ClanLevelsSummary {
            min: min_lvl,
            max: max_lvl,
            average: js_round(sum_lvl / (count_lvl as f64)),
        })
    } else {
        None
    };

    let mut adena = 0.0;
    for (&self_id, &amount) in warehouse_self_ids.iter().zip(warehouse_amounts.iter()) {
        if finite_or_zero(self_id) == 57.0 {
            adena += finite_or_zero(amount);
        }
    }

    AssembledContextBase {
        clan_levels,
        warehouse: ClanWarehouseSummary {
            adena,
            item_stacks: warehouse_self_ids.len() as u32,
        },
        current_goal: compact_goal(current_goal),
        history: history_from_events(events, current_goal),
        learned_constraints: learned_constraints(events),
        recent_meaningful_events: recent_events(events),
    }
}

// ===========================================================================
// Unit Tests
// ===========================================================================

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
    fn test_validate_bmp_header() {
        let clan_bmp = make_8bit_bmp(16, 12, &[(255, 0, 0)], &vec![0u8; 16 * 12]);
        assert_eq!(
            validate_bmp_header(&clan_bmp, "clan"),
            Ok(BmpHeaderInfo {
                width: 16,
                height: 12,
                bits_per_pixel: 8,
            })
        );
        assert_eq!(
            validate_bmp_header(&clan_bmp, "ally"),
            Err(BmpHeaderError::UnexpectedGeometry)
        );
        let ally_bmp = make_8bit_bmp(8, -12, &[(0, 255, 0)], &vec![0u8; 8 * 12]);
        assert_eq!(
            validate_bmp_header(&ally_bmp, "ally"),
            Ok(BmpHeaderInfo {
                width: 8,
                height: 12,
                bits_per_pixel: 8,
            })
        );
        assert_eq!(
            validate_bmp_header(b"NOTABMP", "clan"),
            Err(BmpHeaderError::InvalidBmp)
        );
        assert_eq!(
            validate_bmp_header(&clan_bmp, "invalid"),
            Err(BmpHeaderError::UnknownKind)
        );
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
    fn test_rgba_to_dxt1_dds_matches_opaque_bmp() {
        let mut rgba = vec![0u8; 16 * 12 * 4];
        let mut bmp_pixels = vec![0u8; 16 * 12];
        let palette = [(248, 252, 248), (16, 32, 48)];
        for y in 0..12 {
            for x in 0..16 {
                let idx = (x + y) % 2;
                bmp_pixels[y * 16 + x] = idx as u8;
                let (r, g, b) = palette[idx];
                let off = (y * 16 + x) * 4;
                rgba[off] = r;
                rgba[off + 1] = g;
                rgba[off + 2] = b;
                rgba[off + 3] = 255;
            }
        }
        // Top-down BMP matches RGBA row order
        let bmp = make_8bit_bmp(16, -12, &palette, &bmp_pixels);
        let dds_from_bmp = bmp_to_dxt1_dds(&bmp).unwrap();
        let dds_from_rgba = rgba_to_dxt1_dds(&rgba, 16.0, 12.0).unwrap();
        assert_eq!(dds_from_bmp, dds_from_rgba);

        assert_eq!(
            rgba_to_dxt1_dds(&rgba, 8.0, 12.0),
            Err(RgbaCrestError::UnexpectedGeometry)
        );
        assert_eq!(
            rgba_to_dxt1_dds(&[0u8; 10], 16.0, 12.0),
            Err(RgbaCrestError::UnexpectedPixelBytes)
        );
    }

    #[test]
    fn test_json_parser_and_history() {
        let parsed = parse_json_str(
            r#"{"type":"equipment","target":{"memberId":701,"itemId":1001,"itemName":"Leader \"Armor\" \u0041"},"progress":1,"required":2}"#,
        )
        .unwrap();
        let goal = goal_from_json(&parsed);
        assert_eq!(goal.goal_type, "equipment");
        assert_eq!(
            goal.target.as_ref().unwrap().item_name,
            "Leader \"Armor\" A"
        );

        let events = vec![
            GoalEventInput {
                event_type: "equipment_goal_updated".into(),
                goal_type: "equipment".into(),
                plan: "farm".into(),
                reason_code: "route_recovered".into(),
                occurred_at: 300.0,
                payload_json: Some(r#"{"type":"equipment","target":{"memberId":701,"itemId":1001,"itemName":"Leader Armor"},"progress":0,"required":1}"#.into()),
                ..Default::default()
            },
            GoalEventInput {
                event_type: "equipment_goal_failed".into(),
                goal_type: "equipment".into(),
                plan: "market".into(),
                reason_code: "market_no_offer".into(),
                occurred_at: 200.0,
                payload_json: Some(r#"{"type":"equipment","target":{"memberId":702,"itemId":1002,"itemName":"Healer Armor"},"progress":0,"required":1}"#.into()),
                ..Default::default()
            },
        ];
        let current = GoalInput {
            goal_type: "equipment".into(),
            status: "executing".into(),
            target: Some(GoalTargetInput {
                member_id: 701.0,
                item_id: 1001.0,
                ..Default::default()
            }),
            ..Default::default()
        };
        let hist = history_from_events(&events, Some(&current));
        assert_eq!(hist.current_episode.unwrap().id, "equipment:701:1001:0");
        assert_eq!(hist.previous_goals.len(), 1);
        assert_eq!(hist.previous_goals[0].outcome, "failed");
    }

    #[test]
    fn test_learned_constraints_and_snapshot() {
        let events = vec![
            GoalEventInput {
                event_type: "market_failed".into(),
                plan: "market".into(),
                reason_code: "market_no_offer".into(),
                occurred_at: 100.0,
                ..Default::default()
            },
            GoalEventInput {
                event_type: "market_failed".into(),
                plan: "market".into(),
                reason_code: "market_no_offer".into(),
                occurred_at: 200.0,
                ..Default::default()
            },
            GoalEventInput {
                event_type: "llm_goal_selected".into(),
                plan: "farm".into(),
                reason_code: "better_value".into(),
                occurred_at: 250.0,
                ..Default::default()
            },
            GoalEventInput {
                event_type: "goal_completed".into(),
                plan: "farm".into(),
                reason_code: "goal_completed".into(),
                occurred_at: 300.0,
                ..Default::default()
            },
            GoalEventInput {
                event_type: "step_info".into(),
                plan: "".into(),
                reason_code: "blocked".into(),
                occurred_at: f64::NAN,
                ..Default::default()
            },
        ];
        let constraints = learned_constraints(&events);
        assert_eq!(
            constraints,
            vec![
                LearnedConstraint {
                    plan: "market".into(),
                    reason: "market_no_offer".into(),
                    count: 2,
                    latest_at: 200.0,
                },
                LearnedConstraint {
                    plan: "".into(),
                    reason: "blocked".into(),
                    count: 1,
                    latest_at: 0.0,
                },
            ]
        );

        let base = assemble_context_base(
            &events,
            None,
            &[40.0, 41.0, 0.0, f64::NAN],
            &[57.0, 1419.0, 57.0],
            &[1000.0, 5.0, 250.0],
        );
        assert_eq!(
            base.clan_levels,
            Some(ClanLevelsSummary {
                min: 40.0,
                max: 41.0,
                average: 41.0,
            })
        );
        assert_eq!(
            base.warehouse,
            ClanWarehouseSummary {
                adena: 1250.0,
                item_stacks: 3,
            }
        );
    }

    #[test]
    fn test_json_parser_large_multibyte_and_escapes() {
        let chunk = "Привет мир こんにちは 🚀 \\\"q\\\" \\uD83D\\uDE80 ";
        let repeated = chunk.repeat(2000);
        let json = format!(r#"{{"text":"{repeated}"}}"#);
        let parsed = parse_json_str(&json).expect("large multi-byte JSON must parse");
        let expected_chunk = "Привет мир こんにちは 🚀 \"q\" 🚀 ";
        let expected = expected_chunk.repeat(2000);
        assert_eq!(parsed.get("text").unwrap().as_js_string(), expected);
        assert!(parse_json_str("{\"bad\":\"line\nbreak\"}").is_none());
        assert!(parse_json_str("{\"unterminated\":\"abc").is_none());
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
