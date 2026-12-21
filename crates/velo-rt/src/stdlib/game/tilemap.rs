//! Copy nested Velo rows into compact, session-owned navigation and rendering tables.
use super::*;
use std::path::Path;
use velo_game::tilemap::{Grid, MAX_CELLS, TileMap};

fn point(x: i64, y: i64) -> Vec2 {
    Vec2::new(real(x) as f32, real(y) as f32)
}
fn with_map(f: impl FnOnce(&mut Session) -> Result<i64, String>) -> Result<i64, RtError> {
    session(|s| f(s).map_err(invalid))
}
fn value(v: i64) -> Result<u32, RtError> {
    u32::try_from(v).map_err(|_| invalid("expected a nonnegative 32-bit tile ID or traversal cost"))
}

fn decode_rows(rows: i64) -> Result<(usize, usize, Vec<u32>), RtError> {
    let rows = game_items!(rows);
    let w = items(*rows.first().ok_or_else(|| invalid("empty tile rows"))?)?.len();
    let n = w
        .checked_mul(rows.len())
        .filter(|n| (1..=MAX_CELLS).contains(n))
        .ok_or_else(|| invalid("invalid tile dimensions"))?;
    let mut cells = Vec::with_capacity(n);
    for &row in rows {
        let line = game_items!(row);
        if line.len() != w {
            return Err(invalid("ragged tile rows"));
        }
        for &id in line {
            cells.push(value(id)?);
        }
    }
    Ok((w, rows.len(), cells))
}

std_exports! {
    fn velo_game_tile_rows(rows,size,costs) {
        let (w,h,cells)=decode_rows(rows)?;
        with_map(|s|if costs!=0{
            Ok(s.maps.grids.insert(Grid::new(w,h,cells)?))
        }else{
            Ok(s.maps.maps.insert(TileMap::new(w,h,cells,Vec2::splat(real(size) as f32))?))
        })
    }
    fn velo_game_tile_add(id,rows,name) {
        let (w,h,cells)=decode_rows(rows)?;
        let name=game_str!(name).to_owned();
        with_map(|s|Ok(s.maps.maps.get_mut(id)?.add_layer(w,h,cells,name)? as i64))
    }
    fn velo_game_tile_load(source,size,file) {
        let source=game_str!(source);
        let size=real(size) as f32;
        with_map(|s|{
            let map=if file!=0{TileMap::load(source,size)?}else{TileMap::parse(source,Path::new("."),size)?};
            Ok(s.maps.maps.insert(map))
        })
    }
    fn velo_game_tile_info(id,layer,field) {
        with_map(|s|{
            let map=s.maps.maps.get(id)?;
            Ok(match field{
                0=>map.layer_count(),
                1=>map.layer(layer as usize)?.width,
                2=>map.layer(layer as usize)?.height,
                _=>return Err("invalid tile property".into()),
            } as i64)
        })
    }
    fn velo_game_tile_name(id,layer) {
        session(|s| string(s.maps.maps.get(id).and_then(|map| map.layer(layer as usize)).map_err(invalid)?.name.clone()))
    }
    fn velo_game_tile_get(id,layer,x,y) {
        with_map(|s|Ok(s.maps.maps.get(id)?.layer(layer as usize)?.tile(x as usize,y as usize)? as i64))
    }
    fn velo_game_tile_set(id,layer,x,y,tile) {
        let tile=value(tile)?;
        with_map(|s|{
            s.maps.maps.get_mut(id)?.edit(layer as usize,x as usize,y as usize,tile)?;
            Ok(0)
        })
    }
    fn velo_game_tile_show(id,layer,visible) {
        with_map(|s|{
            s.maps.maps.get_mut(id)?.show(layer as usize,visible!=0)?;
            Ok(0)
        })
    }
    fn velo_game_tile_sheet(id,texture,cols,rows) {
        let (texture,cols,rows)=(nonnegative(texture)?,nonnegative(cols)?,nonnegative(rows)?);
        with_map(|s|{
            s.maps.maps.get_mut(id)?.set_sheet(texture,s.graphics.texture_size(texture)?,cols,rows)?;
            Ok(0)
        })
    }
    fn velo_game_tile_draw(id,x,y,color,gap,layer) {
        let only=(layer != -1).then_some(layer as usize);
        with_map(|s|Ok(s.maps.maps.get_mut(id)?.draw(&mut s.graphics,point(x,y),color as u32,real(gap) as f32,only)? as i64))
    }
    fn velo_game_tile_colliders(id,world,x,y,layer,solid) {
        let solid=value(solid)?;
        with_map(|s|{
            let rects=s.maps.maps.get(id)?.colliders(layer as usize,point(x,y),solid)?;
            let mut created=Vec::with_capacity(rects.len());
            for [x,y,w,h] in rects{
                match s.physics.static_rect(world,x,y,w,h){
                    Ok(body)=>created.push(body),
                    Err(e)=>{
                        for body in created{let _=s.physics.remove(world,body);}
                        return Err(e)
                    }
                }
            }
            Ok(created.len() as i64)
        })
    }
    fn velo_game_tile_grid(id,layer,solid) {
        let solid=value(solid)?;
        with_map(|s|Ok(s.maps.grids.insert(s.maps.maps.get(id)?.layer(layer as usize)?.grid(solid)?)))
    }
    fn velo_game_grid_blocked(id,x,y) {
        with_map(|s|Ok(s.maps.grids.get(id)?.blocked(x as usize,y as usize) as i64))
    }
    fn velo_game_grid_cost(id,x,y,cost) {
        let cost=value(cost)?;
        with_map(|s|{
            s.maps.grids.get_mut(id)?.set_cost(x as usize,y as usize,cost)?;
            Ok(0)
        })
    }
    fn velo_game_grid_path(id,sx,sy,gx,gy) {
        session(|s|{
            let path=s.maps.grids.get(id).map_err(invalid)?.find_path(point(sx,sy),point(gx,gy));
            words(path.into_iter().flat_map(|v|[bits(v.x as f64),bits(v.y as f64)]).collect(),false)
        })
    }
    fn velo_game_grid_flow(id,x,y) {
        with_map(|s|Ok(s.maps.fields.insert(s.maps.grids.get(id)?.flow(point(x,y)))))
    }
    fn velo_game_flow_axis(id,x,y,axis) {
        session(|s|axis_value(s.maps.fields.get(id).map_err(invalid)?.direction(point(x,y)),axis))
    }
    fn velo_game_flow_distance(id,x,y) {
        with_map(|s|Ok(s.maps.fields.get(id)?.distance(point(x,y)).map_or(-1,|d|d as i64)))
    }
    fn velo_game_tile_free(id,kind) {
        with_map(|s|{
            match kind{
                0=>s.maps.maps.remove(id),
                1=>s.maps.grids.remove(id),
                2=>s.maps.fields.remove(id),
                _=>return Err("unknown tile handle kind".into()),
            }
            Ok(0)
        })
    }
}
