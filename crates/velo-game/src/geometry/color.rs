//! Canvas colors use sRGB bytes in 0xRRGGBBAA order with straight alpha.

pub fn rgba(r: i64, g: i64, b: i64, a: i64) -> u32 {
    u32::from_be_bytes([r, g, b, a].map(|c| c.clamp(0, 255) as u8))
}

/// Accept web shorthand as well as full RGB / RGBA literals.
pub fn hex(s: &str) -> Result<u32, String> {
    let s = s.trim();
    let digits = s
        .strip_prefix('#')
        .or_else(|| s.strip_prefix("0x"))
        .unwrap_or(s);
    if !matches!(digits.len(), 3 | 4 | 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Color.hex expects #RGB, #RGBA, #RRGGBB or #RRGGBBAA".into());
    }
    let width = if digits.len() <= 4 { 1 } else { 2 };
    let mut channels = [255; 4];
    for (channel, chunk) in channels
        .iter_mut()
        .zip(digits.as_bytes().chunks_exact(width))
    {
        let nibble = |i: usize| (chunk[i] as char).to_digit(16).unwrap() as u8;
        *channel = nibble(0) * 16 + nibble(width - 1);
    }
    Ok(u32::from_be_bytes(channels))
}

/// Interpolate straight RGBA channels in sRGB byte space.
pub fn lerp(a: u32, b: u32, t: f32) -> u32 {
    let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
    let t = t.clamp(0.0, 1.0);
    u32::from_be_bytes(std::array::from_fn(|i| {
        (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8
    }))
}

/// Hue is in degrees. Saturation and lightness range from zero to one.
pub fn hsl(h: f32, s: f32, l: f32, a: i64) -> u32 {
    let h = h.rem_euclid(360.0) / 60.0;
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s.clamp(0.0, 1.0);
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let rgb = match h as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    let [r, g, b] = rgb.map(|v| ((v + l - c * 0.5) * 255.0).round() as i64);
    rgba(r, g, b, a)
}

pub fn to_hsl(c: u32) -> [f32; 3] {
    let [r, g, b, _] = c.to_be_bytes().map(|v| v as f32 / 255.0);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let l = (high + low) * 0.5;
    let delta = high - low;
    if delta == 0.0 {
        return [0.0, 0.0, l];
    }
    let sector = if high == r {
        (g - b) / delta
    } else if high == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    let s = delta / (1.0 - (2.0 * l - 1.0).abs());
    [(sector * 60.0).rem_euclid(360.0), s.min(1.0), l]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_shorthand_alpha_and_invalid_input() {
        assert_eq!(hex("#38BDF8").unwrap(), 0x38bdf8ff);
        assert_eq!(hex(" #f5A ").unwrap(), 0xff55aaff);
        assert_eq!(hex("0f0a").unwrap(), 0x00ff00aa);
        assert_eq!(hex("0xff000077").unwrap(), 0xff000077);
        for bad in ["", "#", "fffggg", "##fff", "+ff", "abcdefg", "红"] {
            assert!(hex(bad).is_err());
        }
    }

    #[test]
    fn alpha_interpolates_and_channels_saturate() {
        assert_eq!(rgba(-1, 400, 100, 255), 0x00ff64ff);
        assert_eq!(lerp(0xff000000, 0x0000ffff, 0.5), 0x80008080);
        assert_eq!(lerp(0, 77, 1.1), 77);
        assert_eq!(lerp(12, 77, -1.0), 12);
    }

    #[test]
    fn hsl_round_trip_preserves_color_and_wraps_hue() {
        assert_eq!(hsl(-120.0, 1.0, 0.5, 128), 0x0000ff80);
        assert_eq!(hsl(480.0, 1.0, 0.5, 255), 0x00ff00ff);
        assert_eq!(to_hsl(0xffffffff), [0.0, 0.0, 1.0]);
        for c in [
            0, 0x38bdf881, 0xf01010ff, 0xfffffecc, 0x80808000, 0x00010000,
        ] {
            let [h, s, l] = to_hsl(c);
            assert_eq!(hsl(h, s, l, i64::from(c & 255)), c);
        }
    }
}
