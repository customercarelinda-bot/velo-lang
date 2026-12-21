//! Text and font handles are scoped to the active VeloPlay session.
use super::*;

fn handle(id: i64) -> Result<u32, RtError> {
    u32::try_from(id).map_err(|_| invalid("invalid font handle"))
}

std_exports! {
    fn velo_game_font_license() {
        string(velo_game::font::DEFAULT_FONT_LICENSE)
    }
    fn velo_game_font_load(path) {
        session(|g| {
            let id = g.graphics.fonts.load(game_str!(path)).map_err(invalid)?;
            Ok(id as i64)
        })
    }
    fn velo_game_font_measure(id, value, size, wrap, axis) {
        session(|g| {
            let extent = g.graphics.fonts.measure(
                handle(id)?, game_str!(value), real(size) as f32, real(wrap) as f32,
            ).map_err(invalid)?;
            axis_value(extent, axis)
        })
    }
    fn velo_game_text(id, value, x, y, size, color, wrap, align, outline, edge, sx, sy, shade) {
        session(|g| {
            let align = u32::try_from(align).map_err(|_| invalid("invalid text alignment"))?;
            g.graphics.text(
                handle(id)?, game_str!(value), Vec2::new(real(x) as f32, real(y) as f32),
                real(size) as f32, color as u32, real(wrap) as f32, align,
                real(outline) as f32, edge as u32, Vec2::new(real(sx) as f32, real(sy) as f32),
                shade as u32,
            ).map_err(invalid)?;
            Ok(0)
        })
    }
}
