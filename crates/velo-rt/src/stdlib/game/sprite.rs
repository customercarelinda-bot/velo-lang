//! Sprites, atlas cells and render targets all share a window-local texture table.
use super::*;
use velo_game::{
    canvas::{FULL, Graphics, Material, rgba},
    motion::{grid, nine_patch},
};

fn pair(x: i64, y: i64) -> Vec2 {
    Vec2::new(real(x) as f32, real(y) as f32)
}
fn material(tex: i64, filter: i64, blend: i64, shader: i64) -> Result<Material, RtError> {
    if !matches!(filter, 0 | 1) {
        return Err(invalid("unknown texture filter"));
    }
    Ok(Material {
        texture: nonnegative(tex)?,
        linear: filter == 1,
        blend: nonnegative(blend)?,
        shader: nonnegative(shader)?,
    })
}
fn draw(f: impl FnOnce(&mut Graphics) -> Result<(), String>) -> Result<i64, RtError> {
    session(|s| {
        f(&mut s.graphics).map_err(invalid)?;
        Ok(0)
    })
}
fn dimensions(g: &Graphics, tex: u32, requested: Vec2, uv: [f32; 4]) -> Result<Vec2, String> {
    let natural = g.texture_size(tex)? * Vec2::new(uv[2], uv[3]).abs();
    Ok(Vec2::select(
        requested.cmpeq(Vec2::ZERO),
        natural,
        requested,
    ))
}
std_exports! {
    fn velo_game_texture(path) {
        session(|s|Ok(s.graphics.texture(game_str!(path)).map_err(invalid)? as i64))
    }
    fn velo_game_texture_axis(tex,axis) {
        session(|s|axis_value(s.graphics.texture_size(nonnegative(tex)?).map_err(invalid)?,axis))
    }
    fn velo_game_texture_unload(tex) {
        let id = nonnegative(tex)?;
        draw(|g|g.release_texture(id))
    }
    fn velo_game_target(w,h) {
        session(|s|Ok(s.graphics.target(nonnegative(w)?,nonnegative(h)?).map_err(invalid)? as i64))
    }
    fn velo_game_target_bind(id) {
        let target=nonnegative(id)?;
        draw(|g|g.set_target(target))
    }
    fn velo_game_clear_color(color) {
        draw(|g|{g.clear(rgba(color as u32,1.));Ok(())})
    }
    fn velo_game_shader(code) {
        session(|s| Ok(s.graphics.shader(game_str!(code)).map_err(invalid)? as i64))
    }
    fn velo_game_post(shader,amount) {
        let shader=nonnegative(shader)?;
        draw(|g|g.post(shader,real(amount) as f32))
    }
    fn velo_game_draw_calls() {
        session(|s|Ok(s.graphics.draw_calls() as i64))
    }
    fn velo_game_instances() {
        session(|s|Ok(s.graphics.instances() as i64))
    }
    fn velo_game_sprite(tex,filter,cols,rows,frame,x,y,w,h,tint,rotation,scale,ax,ay,opacity,blend,flip_x,flip_y,shader,amount) {
        let m=material(tex,filter,blend,shader)?;
        let uv=grid(nonnegative(cols)?,nonnegative(rows)?,nonnegative(frame)?,flip_x!=0,flip_y!=0).map_err(invalid)?;
        draw(|g|{
            let size=dimensions(g,m.texture,pair(w,h),uv)? * real(scale) as f32;
            g.sprite(m,pair(x,y),size,uv,tint as u32,real(opacity) as f32,real(rotation) as f32,pair(ax,ay),real(amount) as f32)
        })
    }
    fn velo_game_sprites(tex,filter,xy,w,h,tint,opacity,blend,shader,amount) {
        let m=material(tex,filter,blend,shader)?;
        let xy=game_items!(xy);
        if xy.len()%2!=0 {return Err(invalid("expected x,y pairs"))}
        draw(|g|{
            let size=dimensions(g,m.texture,pair(w,h),FULL)?;
            for p in xy.chunks_exact(2){
                g.sprite(m,pair(p[0],p[1]),size,FULL,tint as u32,real(opacity) as f32,0.,Vec2::ZERO,real(amount) as f32)?;
            }
            Ok(())
        })
    }
    fn velo_game_nine_patch(tex,filter,left,top,right,bottom,x,y,w,h,tint,opacity,blend) {
        let m=material(tex,filter,blend,0)?;
        draw(|g|{
            let borders=[left,top,right,bottom].map(|v|real(v) as f32);
            for ([dx,dy,dw,dh],uv) in nine_patch(g.texture_size(m.texture)?,pair(w,h),borders)?{
                g.sprite(m,pair(x,y)+Vec2::new(dx,dy),Vec2::new(dw,dh),uv,tint as u32,real(opacity) as f32,0.,Vec2::ZERO,0.)?;
            }
            Ok(())
        })
    }
}
