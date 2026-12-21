//! Normalize TMX and TMJ into the same representation before interpreting
//! layer offsets, tile GIDs, chunk origins, group visibility and tilesets.
use super::{Atlas, Layer, MAX_CELLS, TileMap, area};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::{GzDecoder, ZlibDecoder};
use glam::Vec2;
use roxmltree::Node;
use serde_json::{Value as Json, json};
use std::{io::Read, path::Path};

const MAX_SOURCE: usize = MAX_CELLS * 16;

fn read_source(file: &Path) -> Result<String, String> {
    let mut source = String::new();
    crate::vpak::open(file)
        .and_then(|f| f.take(MAX_SOURCE as u64 + 1).read_to_string(&mut source))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    if source.len() > MAX_SOURCE {
        return Err("tile source exceeds 256 MiB".into());
    }
    Ok(source)
}

fn xml_attributes(n: Node<'_, '_>) -> Json {
    let mut value = json!({});
    for a in n.attributes() {
        value[a.name()] = match a.name() {
            "name" | "source" | "image" | "type" => Json::String(a.value().into()),
            _ => serde_json::from_str(a.value()).unwrap_or_else(|_| Json::String(a.value().into())),
        };
    }
    value
}
fn xml_data(n: Node<'_, '_>) -> Json {
    if n.children().any(|v| v.has_tag_name("tile")) {
        Json::Array(
            n.children()
                .filter(|v| v.has_tag_name("tile"))
                .map(|el| xml_attributes(el)["gid"].take())
                .collect(),
        )
    } else {
        Json::String(n.text().unwrap_or_default().trim().to_owned())
    }
}

fn xml_node(n: Node<'_, '_>) -> Json {
    let mut result = xml_attributes(n);
    let mut layers = vec![];
    let mut sets = vec![];
    for sub in n.children().filter(|v| v.is_element()) {
        match sub.tag_name().name() {
            "group" | "layer" => layers.push(xml_node(sub)),
            "tileset" => sets.push(xml_node(sub)),
            "image" => {
                result["image"] = Json::String(sub.attribute("source").unwrap_or_default().into())
            }
            "data" => {
                result["encoding"] =
                    Json::String(sub.attribute("encoding").unwrap_or_default().into());
                result["compression"] =
                    Json::String(sub.attribute("compression").unwrap_or_default().into());
                let chunks: Vec<_> = sub
                    .children()
                    .filter(|c| c.has_tag_name("chunk"))
                    .map(|c| {
                        let mut chunk = xml_attributes(c);
                        chunk["data"] = xml_data(c);
                        chunk
                    })
                    .collect();
                if chunks.is_empty() {
                    result["data"] = xml_data(sub);
                } else {
                    result["chunks"] = Json::Array(chunks);
                }
            }
            _ => {}
        }
    }
    if !layers.is_empty() {
        result["layers"] = Json::Array(layers)
    }
    if !sets.is_empty() {
        result["tilesets"] = Json::Array(sets)
    }
    result
}
/// roxmltree 0.20 recurses on elements. Bound its stack before constructing
/// the DOM, skipping quoted attributes, comments and CDATA as opaque text.
fn check_xml_depth(mut source: &str) -> Result<(), String> {
    let mut depth = 0usize;
    while let Some((_, rest)) = source.split_once('<') {
        let skip = if rest.starts_with("!--") {
            Some("-->")
        } else if rest.starts_with("![CDATA[") {
            Some("]]>")
        } else if rest.starts_with('?') {
            Some("?>")
        } else if rest.starts_with('!') {
            return Err("unsupported XML declaration in tile map".into());
        } else {
            None
        };
        if let Some(stop) = skip {
            source = rest.split_once(stop).ok_or("unclosed XML section")?.1;
            continue;
        }
        let mut quote = None;
        let end = rest
            .bytes()
            .position(|b| match quote {
                Some(q) => {
                    if b == q {
                        quote = None
                    };
                    false
                }
                None if b == b'"' || b == b'\'' => {
                    quote = Some(b);
                    false
                }
                None => b == b'>',
            })
            .ok_or("unclosed XML tag")?;
        let tag = &rest[..end];
        if tag.starts_with('/') {
            depth = depth.checked_sub(1).ok_or("unexpected XML closing tag")?;
        } else if !tag.ends_with('/') {
            depth += 1;
            if depth > 64 {
                return Err("too many nested XML elements in tile map".into());
            }
        }
        source = &rest[end + 1..];
    }
    Ok(())
}

fn parse(source: &str) -> Result<Json, String> {
    if source.len() > MAX_SOURCE {
        return Err("tile source exceeds 256 MiB".into());
    }
    let source = source.trim_start_matches('\u{feff}').trim_start();
    if source.starts_with('<') {
        check_xml_depth(source)?;
        let doc = roxmltree::Document::parse_with_options(
            source,
            roxmltree::ParsingOptions {
                nodes_limit: 2_000_000,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        let root = doc.root_element();
        if !matches!(root.tag_name().name(), "map" | "tileset") {
            return Err("expected an orthogonal TMX map or TSX tileset".into());
        }
        Ok(xml_node(root))
    } else {
        serde_json::from_str(source).map_err(|e| e.to_string())
    }
}

fn number(v: &Json, key: &str, default: f32) -> Result<f32, String> {
    if v[key].is_null() {
        return Ok(default);
    }
    let n = v[key].as_f64().unwrap_or(f64::NAN) as f32;
    if n.is_finite() {
        Ok(n)
    } else {
        Err(format!("expected finite {key}"))
    }
}
fn natural(v: &Json, key: &str, default: usize) -> Result<usize, String> {
    if v[key].is_null() {
        return Ok(default);
    }
    v[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("expected nonnegative {key}"))
}
fn integer(v: &Json, key: &str) -> Result<i64, String> {
    v[key]
        .as_i64()
        .filter(|i| i32::try_from(*i).is_ok())
        .ok_or_else(|| format!("invalid tile chunk {key}"))
}
fn gid(v: &Json) -> Result<u32, String> {
    v.as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| "expected an unsigned 32-bit tile ID".into())
}
fn rows(v: &Json) -> Result<(usize, usize, Vec<u32>), String> {
    let rows = v.as_array().ok_or("expected tile rows")?;
    let w = rows
        .first()
        .and_then(|r| r.as_array())
        .ok_or("expected nonempty tile rows")?
        .len();
    let mut cells = Vec::with_capacity(area(w, rows.len())?);
    for row in rows {
        let row = row
            .as_array()
            .filter(|r| r.len() == w)
            .ok_or("ragged tile rows")?;
        for id in row {
            cells.push(gid(id)?);
        }
    }
    Ok((w, rows.len(), cells))
}
fn decode(data: &Json, layer: &Json, count: usize) -> Result<Vec<u32>, String> {
    let result = if let Some(ids) = data.as_array() {
        if ids.len() != count {
            return Err("wrong number of tile IDs".into());
        }
        ids.iter().map(gid).collect::<Result<Vec<_>, _>>()?
    } else {
        let s = data.as_str().ok_or("missing tile data")?;
        match layer["encoding"].as_str().unwrap_or("csv") {
            "base64" => {
                // Bound both the encoded packet and the decompressed payload.
                // Allow overhead for compression headers and line wrapping.
                if s.len() > count * 8 + 4096 {
                    return Err("oversized tile packet".into());
                }
                let raw = STANDARD
                    .decode(s.split_ascii_whitespace().collect::<String>())
                    .map_err(|e| e.to_string())?;
                let mut bytes = vec![];
                let limit = count as u64 * 4 + 1;
                match layer["compression"].as_str().unwrap_or("") {
                    "" => bytes = raw,
                    "zlib" => {
                        ZlibDecoder::new(raw.as_slice())
                            .take(limit)
                            .read_to_end(&mut bytes)
                            .map_err(|e| e.to_string())?;
                    }
                    "gzip" => {
                        GzDecoder::new(raw.as_slice())
                            .take(limit)
                            .read_to_end(&mut bytes)
                            .map_err(|e| e.to_string())?;
                    }
                    c => return Err(format!("unsupported tile compression {c}")),
                }
                if bytes.len() != 4 * count {
                    return Err("incorrect tile packet size".into());
                }
                bytes
                    .chunks_exact(4)
                    .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
                    .collect()
            }
            "csv" => s
                .trim()
                .trim_end_matches(',')
                .split(',')
                .take(count + 1)
                .map(|v| v.trim().parse::<u32>().map_err(|_| "invalid tile CSV"))
                .collect::<Result<Vec<_>, _>>()?,
            name => return Err(format!("unsupported tile encoding {name}")),
        }
    };
    if result.len() != count {
        return Err("wrong number of tile IDs".into());
    }
    Ok(result)
}

/// A finite set of chunks is indexed relative to its top-left occupied chunk.
/// Preserve the signed origin for rendering and collision body generation.
fn chunks(
    entries: &[Json],
    layer: &Json,
    tile: Vec2,
    offset: &mut Vec2,
    mut budget: usize,
) -> Result<(usize, usize, Vec<u32>), String> {
    let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    let mut pieces = Vec::new();
    for c in entries {
        let (x, y) = (integer(c, "x")?, integer(c, "y")?);
        let (w, h) = (natural(c, "width", 0)?, natural(c, "height", 0)?);
        budget = budget
            .checked_sub(area(w, h)?)
            .ok_or("too many chunk cells")?;
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].min(y);
        bounds[2] = bounds[2].max(x + w as i64);
        bounds[3] = bounds[3].max(y + h as i64);
        pieces.push((x, y, w, h, &c["data"]));
    }
    if pieces.is_empty() {
        return Err("empty tile chunks".into());
    }
    let [left, top, right, bottom] = bounds;
    let width = usize::try_from(right - left).map_err(|_| "oversized tile bounds")?;
    let height = usize::try_from(bottom - top).map_err(|_| "oversized tile bounds")?;
    *offset += Vec2::new(left as f32, top as f32) * tile;
    let mut cells = vec![0; area(width, height)?];
    for (x, y, w, h, data) in pieces {
        let from = (y - top) as usize * width + (x - left) as usize;
        for (row, ids) in decode(data, layer, w * h)?.chunks_exact(w).enumerate() {
            let at = from + row * width;
            cells[at..at + w].copy_from_slice(ids);
        }
    }
    Ok((width, height, cells))
}

fn atlas(set: &Json, default: Vec2, dir: &Path) -> Result<Atlas, String> {
    let first = gid(&set["firstgid"])?;
    let external;
    let mut base = dir;
    let data = if let Some(path) = set["source"].as_str() {
        let file = dir.join(path);
        external = (file.clone(), parse(&read_source(&file)?)?);
        base = external.0.parent().unwrap_or(base);
        &external.1
    } else {
        set
    };
    let image = data["image"]
        .as_str()
        .ok_or("tileset requires a single atlas image")?;
    let tile = Vec2::new(
        number(data, "tilewidth", default.x)?,
        number(data, "tileheight", default.y)?,
    );
    let columns = u32::try_from(natural(data, "columns", 0)?).map_err(|_| "invalid columns")?;
    let spacing = number(data, "spacing", 0.)?;
    let margin = number(data, "margin", 0.)?;
    if first == 0 || tile.min_element() <= 0. || spacing < 0. || margin < 0. || image.is_empty() {
        return Err("invalid tileset".into());
    }
    Ok(Atlas {
        first,
        image: Some(base.join(image)),
        texture: None,
        tile,
        columns,
        spacing,
        margin,
    })
}

#[derive(Clone, Copy)]
struct Group {
    offset: Vec2,
    visible: bool,
    opacity: f32,
}
impl TileMap {
    pub fn load(path: &str, tile_size: f32) -> Result<Self, String> {
        let file = crate::vpak::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
        let source = read_source(&file)?;
        Self::parse(&source, file.parent().unwrap_or(Path::new(".")), tile_size)
            .map_err(|e| format!("{path}: {e}"))
    }
    pub fn parse(source: &str, dir: &Path, tile_size: f32) -> Result<Self, String> {
        let root = parse(source)?;
        let size = number(&root, "tile_size", tile_size)?;
        let tile = Vec2::new(
            number(&root, "tilewidth", size)?,
            number(&root, "tileheight", size)?,
        );
        if !tile.is_finite() || tile.min_element() <= 0. {
            return Err("expected positive tile dimensions".into());
        }
        if root.is_array() || root["tiles"].is_array() {
            let (w, h, cells) = rows(if root.is_array() {
                &root
            } else {
                &root["tiles"]
            })?;
            return Self::new(w, h, cells, tile);
        }
        if root["orientation"]
            .as_str()
            .is_some_and(|o| o != "orthogonal")
        {
            return Err("only orthogonal maps are supported".into());
        }
        let mut map = Self {
            tile,
            layers: vec![],
            sets: vec![],
        };
        if let Some(sets) = root["tilesets"].as_array() {
            for set in sets {
                map.sets.push(atlas(set, tile, dir)?);
            }
            map.sets.sort_by_key(|s| s.first);
        }
        let dims = (natural(&root, "width", 0)?, natural(&root, "height", 0)?);
        let parent = Group {
            offset: Vec2::ZERO,
            visible: true,
            opacity: 1.,
        };
        let mut budget = MAX_CELLS;
        map.collect(&root, dims, parent, &mut budget)?;
        if map.layers.is_empty() {
            return Err("no tile layers in map".into());
        }
        Ok(map)
    }

    fn collect(
        &mut self,
        v: &Json,
        dims: (usize, usize),
        parent: Group,
        budget: &mut usize,
    ) -> Result<(), String> {
        if matches!(v["type"].as_str(), Some("objectgroup" | "imagelayer")) {
            return Ok(());
        }
        let mut offset = parent.offset
            + Vec2::new(number(v, "offsetx", 0.)?, number(v, "offsety", 0.)?)
            + self.tile * Vec2::new(number(v, "x", 0.)?, number(v, "y", 0.)?);
        let visible = parent.visible && v["visible"] != false && v["visible"] != 0;
        let opacity = parent.opacity * number(v, "opacity", 1.)?.clamp(0., 1.);
        if let Some(layers) = v["layers"].as_array() {
            for l in layers {
                self.collect(
                    l,
                    dims,
                    Group {
                        offset,
                        visible,
                        opacity,
                    },
                    budget,
                )?
            }
            return Ok(());
        }
        let (width, height, cells) = if let Some(entries) = v["chunks"].as_array() {
            chunks(entries, v, self.tile, &mut offset, *budget)?
        } else if v["data"][0].is_array() {
            rows(&v["data"])?
        } else {
            let w = natural(v, "width", dims.0)?;
            let h = natural(v, "height", dims.1)?;
            (w, h, decode(&v["data"], v, area(w, h)?)?)
        };
        *budget = budget
            .checked_sub(cells.len())
            .ok_or("map exceeds total cell limit")?;
        if !offset.is_finite() {
            return Err("invalid layer offset".into());
        }
        let name = v["name"].as_str().unwrap_or("tiles").to_owned();
        self.layers.push(Layer {
            name,
            width,
            height,
            offset,
            visible,
            opacity,
            cells,
        });
        Ok(())
    }
}
