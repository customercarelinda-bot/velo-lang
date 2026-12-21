//! CPU tessellation for the Canvas triangle batch. All shape coordinates are
//! local to the camera. A positive angle rotates clockwise on a y-down screen.

mod color;
pub use color::{hex, hsl, lerp, rgba, to_hsl};

use glam::Vec2;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, StrokeOptions, StrokeTessellator,
    TessellationResult, VertexBuffers,
    geom::CubicBezierSegment,
    geometry_builder::Positions,
    math::{Angle, Box2D, Point, point, vector},
    path::{
        Winding,
        builder::{BorderRadii, NoAttributes},
        traits::{Build, PathBuilder},
    },
};
use std::cell::RefCell;

const RECT: u32 = 0;
const ROUND_RECT: u32 = 1;
const CIRCLE: u32 = 2;
const ELLIPSE: u32 = 3;
const LINE: u32 = 4;
const POLYGON: u32 = 5;
const BEZIER: u32 = 6;

// Keep the sweep-line storage and indexed mesh buffers between draws.
#[derive(Default)]
struct Scratch {
    fill: FillTessellator,
    outline: StrokeTessellator,
    mesh: VertexBuffers<Point, u32>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

/// Rectangles take top left and size. Circles and ellipses take center and
/// radii. Lines and polygons take endpoints. Cubics take start, two control
/// points and end. A zero stroke fills the shape (one pixel for a line).
/// Scale and rotation use a normalized anchor on the unstroked bounding box.
pub fn triangles(
    kind: u32,
    points: &[Vec2],
    radius: f32,
    stroke: f32,
    rotation: f32,
    scale: Vec2,
    anchor: Vec2,
) -> Result<Vec<Vec2>, String> {
    // Beyond 2^24 a float can no longer represent pixel increments. Reject
    // extreme coordinates before curve flattening can overflow.
    const LIMIT: f32 = 16_777_216.0;
    if !(0.0..=LIMIT).contains(&stroke)
        || !(0.0..=LIMIT).contains(&radius)
        || !rotation.is_finite()
        || !scale.is_finite()
        || !anchor.is_finite()
        || points
            .iter()
            .any(|p| !p.is_finite() || p.abs().max_element() > LIMIT)
    {
        return Err("invalid Canvas coordinates, transform, radius or stroke".into());
    }
    if let [origin, size] = points {
        if matches!(kind, RECT | ROUND_RECT | CIRCLE | ELLIPSE) {
            if size.min_element() < 0.0 {
                return Err("Canvas dimensions must be non-negative".into());
            }
            if size.min_element() == 0.0 {
                return Ok(Vec::new());
            }
        }
        if (kind == RECT || (kind == ROUND_RECT && radius == 0.0)) && stroke == 0.0 {
            let a = *origin;
            let b = a + Vec2::X * size.x;
            let c = a + *size;
            let d = a + Vec2::Y * size.y;
            return transform(vec![a, b, c, a, c, d], a + *size * anchor, rotation, scale);
        }
    }
    let width = if kind == LINE && stroke == 0.0 {
        1.0
    } else {
        stroke
    };
    let tolerance = (0.2 / scale.abs().max_element().max(1.0)).max(0.001);
    SCRATCH.with_borrow_mut(
        |Scratch {
             fill,
             outline,
             mesh,
         }| {
            mesh.clear();
            let mut output = BuffersBuilder::new(mesh, Positions);
            let bounds = if width > 0.0 {
                let options = StrokeOptions::tolerance(tolerance).with_line_width(width);
                path(
                    outline.builder(&options, &mut output),
                    kind,
                    points,
                    radius,
                    false,
                )?
            } else {
                let options = FillOptions::tolerance(tolerance);
                path(
                    fill.builder(&options, &mut output),
                    kind,
                    points,
                    radius,
                    true,
                )?
            };
            let vertices = mesh
                .indices
                .iter()
                .map(|&i| {
                    let p = mesh.vertices[i as usize];
                    Vec2::new(p.x, p.y)
                })
                .collect();
            let pivot = Vec2::new(bounds.min.x, bounds.min.y)
                + Vec2::new(bounds.width(), bounds.height()) * anchor;
            transform(vertices, pivot, rotation, scale)
        },
    )
}

fn transform(
    mut vertices: Vec<Vec2>,
    pivot: Vec2,
    rotation: f32,
    scale: Vec2,
) -> Result<Vec<Vec2>, String> {
    if rotation != 0.0 || scale != Vec2::ONE {
        let rot = Vec2::from_angle(rotation);
        for v in &mut vertices {
            *v = pivot + rot.rotate((*v - pivot) * scale);
        }
    }
    if vertices.iter().any(|v| !v.is_finite()) {
        return Err("Canvas transform exceeds coordinate range".into());
    }
    Ok(vertices)
}

/// Stream directly into either tessellator. Compute bounds before stroking
/// so fill and outline stay registered even at a non-central anchor.
fn path<B: PathBuilder + Build<PathType = TessellationResult>>(
    mut builder: NoAttributes<B>,
    kind: u32,
    points: &[Vec2],
    radius: f32,
    fill: bool,
) -> Result<Box2D, String> {
    let pt = |p: Vec2| point(p.x, p.y);
    let bounds = match (kind, points) {
        (RECT | ROUND_RECT, &[origin, size]) => {
            let bbox = Box2D::new(pt(origin), pt(origin + size));
            if kind == ROUND_RECT && radius > 0.0 {
                let r = BorderRadii::new(radius.min(size.min_element() * 0.5));
                builder.add_rounded_rectangle(&bbox, &r, Winding::Positive);
            } else {
                builder.add_rectangle(&bbox, Winding::Positive);
            }
            bbox
        }
        (CIRCLE | ELLIPSE, &[center, radii]) => {
            if kind == CIRCLE {
                builder.add_circle(pt(center), radii.x, Winding::Positive);
                let r = Vec2::splat(radii.x);
                Box2D::new(pt(center - r), pt(center + r))
            } else {
                builder.add_ellipse(
                    pt(center),
                    vector(radii.x, radii.y),
                    Angle::zero(),
                    Winding::Positive,
                );
                Box2D::new(pt(center - radii), pt(center + radii))
            }
        }
        (LINE, [_, _]) | (POLYGON, [_, _, _, ..]) => {
            let mut min = points[0];
            let mut max = min;
            builder.begin(pt(min));
            for &p in &points[1..] {
                builder.line_to(pt(p));
                min = min.min(p);
                max = max.max(p);
            }
            builder.end(kind == POLYGON);
            Box2D::new(pt(min), pt(max))
        }
        (BEZIER, &[a, b, c, d]) => {
            let curve = CubicBezierSegment {
                from: pt(a),
                ctrl1: pt(b),
                ctrl2: pt(c),
                to: pt(d),
            };
            builder.begin(curve.from);
            builder.cubic_bezier_to(curve.ctrl1, curve.ctrl2, curve.to);
            builder.end(fill);
            curve.bounding_box()
        }
        _ => {
            return Err(format!(
                "invalid Canvas shape {kind} with {} points",
                points.len()
            ));
        }
    };
    builder
        .build()
        .map_err(|e| format!("Canvas tessellation: {e}"))?;
    Ok(bounds)
}

#[cfg(test)]
mod tests;
