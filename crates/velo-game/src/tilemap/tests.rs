use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{
    Compression,
    write::{GzEncoder, ZlibEncoder},
};
use glam::Affine2;
use std::{fs, io::Write, path::Path};

fn parse(src: &str) -> Result<TileMap, String> {
    TileMap::parse(src, Path::new("."), 16.)
}

#[test]
fn astar_accepts_unsorted_node_labels_and_replaces_stale_routes() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Town(u8);
    let path = astar(
        4,
        Town(0),
        Town(3),
        |t| t.0 as usize,
        |t| match t.0 {
            0 => vec![(Town(1), 4), (Town(2), 1)],
            2 => vec![(Town(1), 1), (Town(3), 9)],
            1 => vec![(Town(3), 3)],
            _ => vec![],
        },
        |_, _| 0,
    );
    assert_eq!(path, [Town(0), Town(2), Town(1), Town(3)]);
}

#[test]
fn weighted_astar_and_reverse_flow_charge_destination_costs() {
    let mut grid = Grid::new(3, 2, vec![4, 100, 8, 1, 2, 1]).unwrap();
    let start = Vec2::ZERO;
    let goal = Vec2::X * 2.;
    let route = grid.find_path(start, goal);
    assert_eq!(route, [start, Vec2::Y, Vec2::ONE, goal + Vec2::Y, goal]);
    let field = grid.flow(goal);
    for (i, &p) in route.iter().enumerate() {
        assert_eq!(field.distance(p), Some([12, 11, 9, 8, 0][i]));
        assert_eq!(p + field.direction(p), route[(i + 1).min(4)]);
    }
    grid.set_cost(1, 0, 0).unwrap();
    grid.set_cost(1, 1, 0).unwrap();
    assert!(grid.find_path(start, goal).is_empty());
    assert_eq!(grid.flow(goal).distance(start), None);
    assert_eq!(grid.flow(goal).direction(start), Vec2::ZERO);
    assert_eq!(field.distance(start), Some(12)); // independent snapshot
    assert_eq!(grid.find_path(goal, goal), [goal]);
    assert!(grid.find_path(start, Vec2::X).is_empty());
    assert!(grid.find_path(Vec2::NAN, start).is_empty());
    assert_eq!(grid.flow(Vec2::X).distance(start), None);
}

#[test]
fn merged_rects_rasterize_exactly_on_hidden_layers() {
    let src = r#"{"width":4,"height":3,"tilewidth":4,"tileheight":8,"layers":[
        {"type":"objectgroup","objects":[]},
        {"type":"group","visible":false,"offsetx":3,"layers":[
            {"name":"wall","type":"tilelayer","offsety":5,"data":[1,2147483649,0,2,1,1,0,2,0,1,1,0]}
        ]},
        {"name":"ground","data":[[1,2,3]]}
    ]}"#;
    let mut map = parse(src).unwrap();
    assert_eq!(map.layer_count(), 2);
    let wall = map.layer(0).unwrap();
    assert_eq!(wall.name, "wall");
    assert_eq!(wall.tile(1, 0), Ok(1));
    assert!(wall.grid(1).unwrap().blocked(1, 0));
    assert!(!wall.grid(1).unwrap().blocked(3, 0));
    let origin = Vec2::new(-1., 5.);
    assert_eq!(
        map.colliders(0, origin, 0).unwrap(),
        [[2., 10., 8., 16.], [14., 10., 4., 16.], [6., 26., 8., 8.]]
    );
    assert_eq!(map.colliders(0, origin, 2).unwrap(), [[14., 10., 4., 16.]]);
    let mut g = Graphics::default();
    g.resize(32, 32);
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., None), Ok(3));
    map.show(0, true).unwrap();
    map.edit(0, 0, 0, 0).unwrap();
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., Some(0)), Ok(7));
}

#[test]
fn culling_hits_only_visible_cells_in_camera_and_render_target() {
    let mut map = TileMap::new(1024, 128, vec![1; 1024 * 128], Vec2::splat(16.)).unwrap();
    let mut g = Graphics::default();
    g.resize(32, 16);
    let sheet = g.target(32, 16).unwrap();
    map.set_sheet(sheet, Vec2::new(32., 16.), 2, 1).unwrap();
    map.edit(0, 0, 0, H_FLIP | 2).unwrap();
    map.edit(0, 1, 0, DIAGONAL | V_FLIP | 1).unwrap();
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., None), Ok(2));
    assert_eq!(g.instances.len(), 2);
    assert_eq!(g.instances[0].uv, [1., 0., -0.5, 1.]);
    assert_eq!(g.instances[1].uv, [0.5, 1., -0.5, -1.]);
    assert_eq!(g.draw_calls(), 1);
    g.camera(Affine2::from_translation(Vec2::new(-4097., -31.)));
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., None), Ok(6));
    assert_eq!(
        map.draw(&mut g, Vec2::splat(5000.), u32::MAX, 0., None),
        Ok(0)
    );
    let offscreen = g.target(16, 16).unwrap();
    g.set_target(offscreen).unwrap();
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., None), Ok(1));
}

#[test]
fn tmx_infinite_map_preserves_negative_chunk_positions() {
    let src = r#"<map tilewidth="8" tileheight="16" infinite="1">
    <layer name="地形"><data encoding="csv">
    <chunk x="-1" y="-2" width="2" height="1">1,0</chunk>
    <chunk x="1" y="-1" width="2" height="1">0,3</chunk>
    </data></layer>
    <layer width="1" height="1"><data><tile gid="2"/></data></layer>
    </map>"#;
    let map = parse(src).unwrap();
    assert_eq!(&map.layer(0).unwrap().name, "地形");
    assert_eq!(map.layer(0).unwrap().tile(3, 1), Ok(3));
    assert_eq!(map.layer(1).unwrap().tile(0, 0), Ok(2));
    assert_eq!(
        map.colliders(0, Vec2::ZERO, 0).unwrap(),
        [[-8., -32., 8., 16.], [16., -16., 8., 16.]]
    );
}

#[test]
fn bounded_compressed_packets_match_uncompressed_tiled_data() {
    let bytes = [1, 0, 0, 0, 2, 0, 0, 128];
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    zlib.write_all(&bytes).unwrap();
    gzip.write_all(&bytes).unwrap();
    for (kind, packet) in [
        ("", bytes.to_vec()),
        ("zlib", zlib.finish().unwrap()),
        ("gzip", gzip.finish().unwrap()),
    ] {
        let data = STANDARD.encode(packet);
        let src = format!(
            r#"<map width="2" height="1"><layer><data encoding="base64" compression="{kind}">{data}</data></layer></map>"#
        );
        let map = parse(&src).unwrap();
        assert_eq!(map.layer(0).unwrap().tile(1, 0), Ok(2));
        assert!(parse(&src.replace("width=\"2\"", "width=\"1\"")).is_err());
    }
}

#[test]
fn external_tilesets_resolve_relative_to_source_files() {
    let dir = std::env::temp_dir().join(format!("velo-tile-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let assets = dir.join("atlas");
    fs::create_dir(&assets).unwrap();
    let path = dir.join("level.tmj");
    let tsx = assets.join("base.tsx");
    let png = assets.join("tiles.png");
    image::RgbaImage::new(32, 16).save(&png).unwrap();
    fs::write(&tsx,r#"<tileset tilewidth="16" tileheight="16" columns="2"><image source="tiles.png"/></tileset>"#).unwrap();
    fs::write(&path,r#"{"width":2,"height":1,"tilesets":[{"firstgid":5,"source":"atlas/base.tsx"}],"layers":[{"data":[5,6]}]}"#).unwrap();
    let mut map = TileMap::load(path.to_str().unwrap(), 16.).unwrap();
    let mut g = Graphics::default();
    g.resize(32, 16);
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., None), Ok(2));
    assert_eq!(g.instances[1].uv, [0.5, 0., 0.5, 1.]);
    for f in [path, tsx, png] {
        fs::remove_file(f).unwrap();
    }
    fs::remove_dir(assets).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn appending_layers_preserves_names_and_drawing_order() {
    let mut map = parse("[[0,1]]").unwrap();
    assert!(map.add_layer(2, 1, vec![0], "bad".into()).is_err());
    assert_eq!(map.add_layer(2, 1, vec![5, 0], "fg".into()), Ok(1));
    assert_eq!(map.layer(1).unwrap().name, "fg");
    assert_eq!(map.layer(1).unwrap().tile(0, 0), Ok(5));
    let mut g = Graphics::default();
    g.resize(32, 16);
    assert_eq!(map.draw(&mut g, Vec2::ZERO, u32::MAX, 0., None), Ok(2));
}

#[test]
fn oversized_decompression_and_excessive_xml_depth_return_errors() {
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::best());
    zlib.write_all(&vec![0u8; 1024 * 1024]).unwrap();
    let data = STANDARD.encode(zlib.finish().unwrap());
    let src = format!(
        r#"<map width="1" height="1"><layer><data encoding="base64" compression="zlib">{data}</data></layer></map>"#
    );
    assert_eq!(
        parse(&src).err().as_deref(),
        Some("incorrect tile packet size")
    );
    let nested = format!(
        "<map>{}{}</map>",
        "<layer>".repeat(1000),
        "</layer>".repeat(1000)
    );
    assert!(parse(&nested).is_err());
}

#[test]
fn invalid_dimensions_coordinates_and_packets_report_errors() {
    for bad in [
        "[]",
        "[[1],[0,1]]",
        "[[-1]]",
        r#"{"width":16384,"height":16384,"data":[]}"#,
        r#"{"tile_size":0,"tiles":[[1]]}"#,
        r#"<map><layer width="2" height="1"><data encoding="csv">1</data></layer></map>"#,
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
    let mut map = parse("[[0,1]]").unwrap();
    assert!(map.edit(0, 2, 0, 1).is_err());
    assert!(map.edit(1, 0, 0, 1).is_err());
    let mut entries = Table::default();
    let id = entries.insert(map);
    entries.remove(id);
    assert!(entries.get(id).is_err());
}
