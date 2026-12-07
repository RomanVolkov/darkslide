use darkslide_core::types::{Adjustments, default_curve_points};

const FNV_OFFSET: u32 = 0x811c_9dc5;
const FNV_PRIME: u32 = 0x0100_0193;

#[inline]
fn hash_byte(h: u32, b: u8) -> u32 {
    (h ^ (b as u32)).wrapping_mul(FNV_PRIME)
}

#[inline]
fn hash_f64(mut h: u32, n: f64) -> u32 {
    let normalized = if n == 0.0 || !n.is_finite() { 0.0 } else { n };
    for b in normalized.to_le_bytes() {
        h = hash_byte(h, b);
    }
    h
}

#[inline]
fn hash_f32(h: u32, n: f32) -> u32 {
    // Normalize -0.0 and non-finite, widen exact f32 bit value to f64
    // (matches JS `Math.fround(n)` written into a Float64Array).
    let normalized = if n == 0.0 || !n.is_finite() {
        0.0f64
    } else {
        n as f64
    };
    hash_f64(h, normalized)
}

/// Canonical deterministic 32-bit FNV-1a hash over all user-editable fields of
/// `Adjustments`.
///
/// Intentionally excludes `as_shot_wb` (read-only source EXIF metadata) so an
/// asset's edit hash is identical before and after full-res EXIF acquisition.
/// Must stay bit-for-bit aligned with `hashAdjustmentsHex` in
/// `src/utils/adjustmentsHash.ts`.
pub fn hash_adjustments_u32(adj: &Adjustments) -> u32 {
    let mut h = FNV_OFFSET;

    h = hash_f32(h, adj.light.exposure);
    h = hash_f64(h, adj.light.contrast as f64);
    h = hash_f64(h, adj.light.highlights as f64);
    h = hash_f64(h, adj.light.shadows as f64);
    h = hash_f64(h, adj.light.whites as f64);
    h = hash_f64(h, adj.light.blacks as f64);
    h = hash_f64(h, adj.light.brightness as f64);

    h = hash_f64(h, adj.color.temperature as f64);
    h = hash_f64(h, adj.color.tint as f64);

    h = hash_f64(h, adj.hsl.hue as f64);
    h = hash_f64(h, adj.hsl.saturation as f64);
    h = hash_f64(h, adj.hsl.vibrance as f64);

    h = hash_f64(h, adj.detail.black_point as f64);
    h = hash_f64(h, adj.detail.texture as f64);
    h = hash_f64(h, adj.detail.clarity as f64);
    h = hash_f64(h, adj.detail.sharpen.amount as f64);
    h = hash_f64(h, adj.detail.sharpen.radius as f64);
    h = hash_f64(h, adj.detail.grain.amount as f64);
    h = hash_f64(h, adj.detail.grain.size as f64);
    h = hash_f64(h, adj.detail.grain.roughness as f64);
    h = hash_f64(h, adj.detail.denoise.strength as f64);
    h = hash_f64(h, adj.detail.denoise.preserve as f64);

    h = hash_f64(h, adj.rotation as f64);

    match adj.lut_id {
        Some(id) => {
            h = hash_byte(h, 1);
            h = hash_f64(h, id as f64);
        }
        None => {
            h = hash_byte(h, 0);
        }
    }
    h = hash_f64(h, adj.lut_intensity as f64);

    h = hash_f32(h, adj.geometry.straighten);
    h = hash_f32(h, adj.geometry.zoom);
    h = hash_f32(h, adj.geometry.crop_x);
    h = hash_f32(h, adj.geometry.crop_y);
    h = hash_f32(h, adj.geometry.distortion);
    h = hash_f32(h, adj.geometry.perspective_v);
    h = hash_f32(h, adj.geometry.perspective_h);

    for channel in [
        &adj.curves.rgb,
        &adj.curves.red,
        &adj.curves.green,
        &adj.curves.blue,
    ] {
        h = hash_f64(h, channel.len() as f64);
        for pt in channel {
            h = hash_f64(h, pt.x);
            h = hash_f64(h, pt.y);
        }
    }

    for tone in [
        &adj.color_balance.shadows,
        &adj.color_balance.midtones,
        &adj.color_balance.highlights,
    ] {
        h = hash_f32(h, tone.hue);
        h = hash_f32(h, tone.saturation);
        h = hash_f32(h, tone.luminance);
    }

    for ch in [
        &adj.selective_color.red,
        &adj.selective_color.orange,
        &adj.selective_color.yellow,
        &adj.selective_color.green,
        &adj.selective_color.aqua,
        &adj.selective_color.blue,
        &adj.selective_color.purple,
        &adj.selective_color.magenta,
    ] {
        h = hash_f32(h, ch.hue);
        h = hash_f32(h, ch.saturation);
        h = hash_f32(h, ch.luminance);
    }

    h
}

/// Canonical 8-char lowercase hex digest for storing in SQLite
/// `last_committed_hash` and comparing with TypeScript's `hashAdjustmentsHex`.
pub fn hash_adjustments_hex(adj: &Adjustments) -> String {
    format!("{:08x}", hash_adjustments_u32(adj))
}

fn is_default_curve(pts: &[darkslide_core::types::CurvePoint]) -> bool {
    let def = default_curve_points();
    pts.len() == def.len()
        && pts
            .iter()
            .zip(def.iter())
            .all(|(a, b)| a.x == b.x && a.y == b.y)
}

/// Returns `true` when every user-editable adjustment is at its default value
/// (ignoring `as_shot_wb`, which is read-only source EXIF metadata).
pub fn is_user_unedited(adj: &Adjustments) -> bool {
    let def = Adjustments::default();
    adj.light.exposure == def.light.exposure
        && adj.light.contrast == def.light.contrast
        && adj.light.highlights == def.light.highlights
        && adj.light.shadows == def.light.shadows
        && adj.light.whites == def.light.whites
        && adj.light.blacks == def.light.blacks
        && adj.light.brightness == def.light.brightness
        && adj.color.temperature == def.color.temperature
        && adj.color.tint == def.color.tint
        && adj.hsl.hue == def.hsl.hue
        && adj.hsl.saturation == def.hsl.saturation
        && adj.hsl.vibrance == def.hsl.vibrance
        && adj.detail.black_point == def.detail.black_point
        && adj.detail.texture == def.detail.texture
        && adj.detail.clarity == def.detail.clarity
        && adj.detail.sharpen.amount == def.detail.sharpen.amount
        && adj.detail.sharpen.radius == def.detail.sharpen.radius
        && adj.detail.grain.amount == def.detail.grain.amount
        && adj.detail.grain.size == def.detail.grain.size
        && adj.detail.grain.roughness == def.detail.grain.roughness
        && adj.detail.denoise.strength == def.detail.denoise.strength
        && adj.detail.denoise.preserve == def.detail.denoise.preserve
        && adj.rotation == def.rotation
        && adj.lut_id == def.lut_id
        && adj.lut_intensity == def.lut_intensity
        && adj.geometry.straighten == def.geometry.straighten
        && adj.geometry.zoom == def.geometry.zoom
        && adj.geometry.crop_x == def.geometry.crop_x
        && adj.geometry.crop_y == def.geometry.crop_y
        && adj.geometry.distortion == def.geometry.distortion
        && adj.geometry.perspective_v == def.geometry.perspective_v
        && adj.geometry.perspective_h == def.geometry.perspective_h
        && adj.color_balance == def.color_balance
        && adj.selective_color == def.selective_color
        && is_default_curve(&adj.curves.rgb)
        && is_default_curve(&adj.curves.red)
        && is_default_curve(&adj.curves.green)
        && is_default_curve(&adj.curves.blue)
}
