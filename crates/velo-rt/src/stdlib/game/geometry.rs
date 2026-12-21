//! Solid geometry, stroked paths and packed RGBA colors for std.game.
use super::*;
use velo_game::geometry as shapes;

fn point(x: i64, y: i64) -> Vec2 {
    Vec2::new(real(x) as f32, real(y) as f32)
}

fn draw(
    kind: i64,
    points: &[Vec2],
    radius: f32,
    [color, stroke, rotation, scale, ax, ay, opacity, blend]: [i64; 8],
) -> Result<i64, RtError> {
    let vertices = shapes::triangles(
        u32::try_from(kind).map_err(|_| invalid("invalid shape"))?,
        points,
        radius,
        real(stroke) as f32,
        real(rotation) as f32,
        point(scale, scale),
        point(ax, ay),
    )
    .map_err(invalid)?;
    let opacity = real(opacity) as f32;
    if !opacity.is_finite() {
        return Err(invalid("invalid opacity"));
    }
    let blend = u32::try_from(blend).map_err(|_| invalid("invalid blend"))?;
    session(|g| {
        g.graphics
            .triangles(&vertices, color as u32, opacity, blend)
            .map_err(invalid)?;
        Ok(0)
    })
}

std_exports! {
    fn velo_game_color_hex(value) {
        Ok(shapes::hex(game_str!(value)).map_err(invalid)? as i64)
    }
    fn velo_game_color_rgb(r, g, b, a) {
        Ok(shapes::rgba(r, g, b, a) as i64)
    }
    fn velo_game_color_hsl(h, s, l, a) {
        Ok(shapes::hsl(real(h) as f32, real(s) as f32, real(l) as f32, a) as i64)
    }
    fn velo_game_color_lerp(a, b, t) {
        Ok(shapes::lerp(a as u32, b as u32, real(t) as f32) as i64)
    }
    fn velo_game_color_to_hsl(color) {
        let hsl = shapes::to_hsl(color as u32);
        words(hsl.map(|x| bits(x as f64)).to_vec(), false)
    }
    fn velo_game_color_to_rgb(color, alpha) {
        let channels = (color as u32).to_be_bytes().map(i64::from);
        let count = if alpha == 0 { 3 } else { 4 };
        words(channels[..count].to_vec(), false)
    }
    fn velo_game_shape(kind, x, y, w, h, radius, color, stroke, rotation, scale, ax, ay, opacity, blend) {
        draw(kind, &[point(x, y), point(w, h)], real(radius) as f32,
            [color, stroke, rotation, scale, ax, ay, opacity, blend])
    }
    fn velo_game_path(kind, coords, color, stroke, rotation, scale, ax, ay, opacity, blend) {
        let coordinates = game_items!(coords);
        if coordinates.len() % 2 != 0 {
            return Err(invalid("expected alternating x, y coordinates"));
        }
        let points: Vec<_> = coordinates.chunks_exact(2).map(|p| point(p[0], p[1])).collect();
        draw(kind, &points, 0.0, [color, stroke, rotation, scale, ax, ay, opacity, blend])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_abi_joins_fills_until_a_blend_change() {
        let points = [point(bits(1.0), bits(2.0)), point(bits(40.0), bits(20.0))];
        let mut style = [
            0x38bdf8ff,
            0,
            0,
            bits(1.0),
            bits(0.5),
            bits(0.5),
            bits(1.0),
            0,
        ];
        draw(0, &points, 0.0, style).unwrap();
        style[0] = 0xff0080ff;
        draw(1, &points, 4.0, style).unwrap();
        style[7] = 1;
        draw(3, &points, 0.0, style).unwrap();
        style[7] = 3;
        assert!(draw(0, &points, 0.0, style).is_err());
        session(|g| {
            assert_eq!(g.graphics.draw_calls(), 2);
            assert!(g.graphics.instances() > 4);
            g.close();
            Ok(0)
        })
        .unwrap();
    }
}
