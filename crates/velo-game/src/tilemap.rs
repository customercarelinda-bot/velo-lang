//! Orthogonal tile layers in map order. GIDs retain Tiled flip flags, but
//! queries, navigation and collision use the underlying tile identifier.
mod load;
mod path;
pub use path::{FlowField, Grid, astar};

use crate::{
    Vec2,
    canvas::{Graphics, Material},
};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

#[cfg(test)]
mod tests;

const MASK: u32 = 0x0fff_ffff;
const H_FLIP: u32 = 1 << 31;
const V_FLIP: u32 = 1 << 30;
const DIAGONAL: u32 = 1 << 29;
pub const MAX_CELLS: usize = 16_777_216;

fn area(width: usize, height: usize) -> Result<usize, String> {
    width
        .checked_mul(height)
        .filter(|n| (1..=MAX_CELLS).contains(n))
        .ok_or_else(|| "tile layer must have 1..16777216 cells".into())
}

#[derive(Default)]
pub struct Maps {
    pub maps: Table<TileMap>,
    pub grids: Table<Grid>,
    pub fields: Table<FlowField>,
}
pub struct Table<T> {
    values: HashMap<i64, T>,
    serial: i64,
}
impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            values: HashMap::new(),
            serial: 0,
        }
    }
}
impl<T> Table<T> {
    pub fn insert(&mut self, value: T) -> i64 {
        self.serial += 1;
        self.values.insert(self.serial, value);
        self.serial
    }
    pub fn get(&self, id: i64) -> Result<&T, String> {
        self.values
            .get(&id)
            .ok_or_else(|| "invalid or released tilemap handle".into())
    }
    pub fn get_mut(&mut self, id: i64) -> Result<&mut T, String> {
        self.values
            .get_mut(&id)
            .ok_or_else(|| "invalid or released tilemap handle".into())
    }
    pub fn remove(&mut self, id: i64) {
        self.values.remove(&id);
    }
}

pub struct TileMap {
    tile: Vec2,
    layers: Vec<Layer>,
    sets: Vec<Atlas>,
}

pub struct Layer {
    pub name: String,
    pub width: usize,
    pub height: usize,
    offset: Vec2,
    opacity: f32,
    visible: bool,
    cells: Vec<u32>,
}

struct Atlas {
    first: u32,
    image: Option<PathBuf>,
    texture: Option<u32>,
    tile: Vec2,
    columns: u32,
    spacing: f32,
    margin: f32,
}
impl Atlas {
    /// Convert Tiled's diagonal-first transform into one sprite rotation
    /// and two UV flips. Keep the destination extent for rectangular tiles.
    fn draw(
        &mut self,
        g: &mut Graphics,
        gid: u32,
        center: Vec2,
        size: Vec2,
        tint: u32,
        opacity: f32,
    ) -> Result<(), String> {
        let texture = match self.texture {
            Some(id) => id,
            None => {
                let path = self
                    .image
                    .as_ref()
                    .and_then(|p| p.to_str())
                    .ok_or("tileset has no UTF-8 image path")?;
                let id = g.texture(path)?;
                self.texture = Some(id);
                id
            }
        };
        let dimensions = g.texture_size(texture)?;
        let stride = self.tile + Vec2::splat(self.spacing);
        let columns = if self.columns > 0 {
            self.columns
        } else {
            ((dimensions.x - self.margin * 2. + self.spacing) / stride.x).floor() as u32
        };
        if columns == 0 {
            return Err("tileset image is too small".into());
        }
        let frame = (gid & MASK) - self.first;
        let base = Vec2::new((frame % columns) as f32, (frame / columns) as f32) * stride
            + Vec2::splat(self.margin);
        if (base + self.tile).cmpgt(dimensions).any() {
            return Err("tile ID outside tileset image".into());
        }
        let (h, v) = (gid & H_FLIP != 0, gid & V_FLIP != 0);
        let (flip_x, flip_y, angle, extent) = if gid & DIAGONAL != 0 {
            (
                v,
                !h,
                std::f32::consts::FRAC_PI_2,
                Vec2::new(size.y, size.x),
            )
        } else {
            (h, v, 0., size)
        };
        let mut origin = base / dimensions;
        let mut delta = self.tile / dimensions;
        if flip_x {
            origin.x += delta.x;
            delta.x = -delta.x
        }
        if flip_y {
            origin.y += delta.y;
            delta.y = -delta.y
        }
        g.sprite(
            Material {
                texture,
                ..Default::default()
            },
            center,
            extent,
            [origin.x, origin.y, delta.x, delta.y],
            tint,
            opacity,
            angle,
            Vec2::splat(0.5),
            0.,
        )
    }
}

impl Layer {
    fn idx(&self, x: usize, y: usize) -> Result<usize, String> {
        if x < self.width && y < self.height {
            Ok(y * self.width + x)
        } else {
            Err("cell outside tile layer".into())
        }
    }
    pub fn tile(&self, x: usize, y: usize) -> Result<u32, String> {
        Ok(self.cells[self.idx(x, y)?] & MASK)
    }
    pub fn grid(&self, solid: u32) -> Result<Grid, String> {
        let costs = self
            .cells
            .iter()
            .map(|g| u32::from(!wall(*g, solid)))
            .collect();
        Grid::new(self.width, self.height, costs)
    }
}
fn wall(gid: u32, solid: u32) -> bool {
    let tile = gid & MASK;
    tile != 0 && (solid == 0 || tile == solid)
}

impl TileMap {
    pub fn new(width: usize, height: usize, cells: Vec<u32>, tile: Vec2) -> Result<Self, String> {
        if !tile.is_finite() || tile.min_element() <= 0. {
            return Err("expected positive tile dimensions".into());
        }
        let mut map = Self {
            tile,
            layers: vec![],
            sets: vec![],
        };
        map.add_layer(width, height, cells, "tiles".into())?;
        Ok(map)
    }
    /// Append a layer in painter's order, aligned to the map's origin.
    pub fn add_layer(
        &mut self,
        width: usize,
        height: usize,
        cells: Vec<u32>,
        name: String,
    ) -> Result<usize, String> {
        if cells.len() != area(width, height)? {
            return Err("wrong number of tiles in layer".into());
        }
        if cells.len() + self.layers.iter().map(|l| l.cells.len()).sum::<usize>() > MAX_CELLS {
            return Err("map exceeds total cell limit".into());
        }
        let index = self.layers.len();
        self.layers.push(Layer {
            name,
            width,
            height,
            cells,
            offset: Vec2::ZERO,
            opacity: 1.,
            visible: true,
        });
        Ok(index)
    }
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }
    pub fn layer(&self, index: usize) -> Result<&Layer, String> {
        self.layers
            .get(index)
            .ok_or_else(|| "unknown tile layer".into())
    }
    pub fn edit(&mut self, index: usize, x: usize, y: usize, gid: u32) -> Result<(), String> {
        let at = self.layer(index)?.idx(x, y)?;
        self.layers[index].cells[at] = gid;
        Ok(())
    }
    pub fn show(&mut self, index: usize, enabled: bool) -> Result<(), String> {
        self.layer(index)?;
        self.layers[index].visible = enabled;
        Ok(())
    }
    pub fn tile_size(&self) -> Vec2 {
        self.tile
    }
    pub fn set_sheet(
        &mut self,
        texture: u32,
        size: Vec2,
        cols: u32,
        rows: u32,
    ) -> Result<(), String> {
        if cols == 0
            || rows == 0
            || cols as f32 > size.x
            || rows as f32 > size.y
            || size.x % cols as f32 != 0.
            || size.y % rows as f32 != 0.
        {
            return Err("tileset grid must evenly divide the image".into());
        }
        self.sets = vec![Atlas {
            first: 1,
            image: None,
            texture: Some(texture),
            tile: size / Vec2::new(cols as f32, rows as f32),
            columns: cols,
            spacing: 0.,
            margin: 0.,
        }];
        Ok(())
    }
    /// Merge adjacent solid cells into runs, then extend identical runs
    /// vertically. Hidden collision layers still contribute bodies.
    pub fn colliders(
        &self,
        index: usize,
        origin: Vec2,
        solid: u32,
    ) -> Result<Vec<[f32; 4]>, String> {
        if !origin.is_finite() {
            return Err("invalid map position".into());
        }
        let layer = self.layer(index)?;
        let offset = layer.offset + origin;
        let mut rectangles: Vec<[f32; 4]> = Vec::new();
        let mut previous = BTreeMap::<(usize, usize), usize>::new();
        for (y, row) in layer.cells.chunks_exact(layer.width).enumerate() {
            let mut next = BTreeMap::new();
            let mut x = 0;
            while x < row.len() {
                if !wall(row[x], solid) {
                    x += 1;
                    continue;
                }
                let left = x;
                while x < row.len() && wall(row[x], solid) {
                    x += 1
                }
                let key = (left, x);
                let i = match previous.get(&key).copied() {
                    Some(index) => {
                        rectangles[index][3] += self.tile.y;
                        index
                    }
                    None => {
                        let pos = offset + self.tile * Vec2::new(left as f32, y as f32);
                        rectangles.push([
                            pos.x,
                            pos.y,
                            self.tile.x * (x - left) as f32,
                            self.tile.y,
                        ]);
                        rectangles.len() - 1
                    }
                };
                next.insert(key, i);
            }
            previous = next;
        }
        Ok(rectangles)
    }

    pub fn draw(
        &mut self,
        g: &mut Graphics,
        origin: Vec2,
        color: u32,
        gap: f32,
        only: Option<usize>,
    ) -> Result<usize, String> {
        if !origin.is_finite() || !(0.0..self.tile.min_element()).contains(&gap) {
            return Err("invalid map position or tile gap".into());
        }
        if let Some(k) = only {
            self.layer(k)?;
        }
        let (lo, hi) = g.visible_bounds();
        let mut count = 0;
        for (index, layer) in self.layers.iter().enumerate() {
            if !layer.visible || layer.opacity == 0. || only.is_some_and(|i| i != index) {
                continue;
            }
            let offset = layer.offset + origin;
            let start = ((lo - offset) / self.tile).floor().as_uvec2();
            let end = ((hi - offset) / self.tile).ceil().as_uvec2();
            let size = self.tile - Vec2::splat(gap);
            for y in start.y as usize..layer.height.min(end.y as usize) {
                for x in start.x as usize..layer.width.min(end.x as usize) {
                    let gid = layer.cells[y * layer.width + x];
                    let raw = gid & MASK;
                    if raw == 0 {
                        continue;
                    }
                    let center =
                        offset + (Vec2::new(x as f32, y as f32) + Vec2::splat(0.5)) * self.tile;
                    if self.sets.is_empty() {
                        let a = center - size * 0.5;
                        let b = center + size * 0.5;
                        let tr = Vec2::new(b.x, a.y);
                        let bl = Vec2::new(a.x, b.y);
                        g.triangles(&[a, tr, bl, tr, b, bl], color, layer.opacity, 0)?;
                    } else {
                        let i = self
                            .sets
                            .partition_point(|s| s.first <= raw)
                            .checked_sub(1)
                            .ok_or("tile precedes first tileset")?;
                        self.sets[i].draw(g, gid, center, size, color, layer.opacity)?;
                    }
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}
