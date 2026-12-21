//! Immediate-mode screen widgets. State follows an explicit identity, or the
//! widget role and screen position. A press belongs to one widget until release.
use crate::{Vec2, canvas::Graphics, geometry, input::Input};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

#[cfg(test)]
mod tests;
const ICE: u32 = 0xE8F5FFFF;
const TEAL: u32 = 0x66E6CEFF;
const INK: u32 = 0x10213AFF;
const EDGE: u32 = 0x43617FFF;
const DIM: u32 = 0xA2B9D3FF;
const SUN: u32 = 0xFFBF62FF;
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Kind {
    Button,
    Health,
    Slider,
    Check,
    Dialog,
    Stick,
}
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Id {
    At(Kind, [u32; 2]),
    Explicit(Kind, i64),
}
#[derive(Clone, Copy)]
pub struct Area {
    pub pos: Vec2,
    pub size: Vec2,
}
impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            pos: Vec2::new(x, y),
            size: Vec2::new(w, h),
        }
    }
    fn center(self) -> Vec2 {
        self.pos + self.size * 0.5
    }
    fn inset(self, amount: f32) -> Self {
        Self {
            pos: self.pos + amount,
            size: self.size - 2. * amount,
        }
    }
    fn contains(self, p: Vec2) -> bool {
        p.cmpge(self.pos).all() && p.cmplt(self.pos + self.size).all()
    }
    fn id(self, kind: Kind, custom: i64) -> Id {
        if custom != 0 {
            Id::Explicit(kind, custom)
        } else {
            Id::At(kind, self.pos.to_array().map(f32::to_bits))
        }
    }
    fn validate(self) -> Result<()> {
        if !self.pos.is_finite() || !self.size.is_finite() || self.size.min_element() <= 0. {
            return Err("UI needs finite pixel coordinates and positive dimensions".into());
        }
        Ok(())
    }
}
#[derive(Default)]
struct Animation {
    last: u64,
    hover: f32,
    compression: f32,
    hp: f32,
    trail: f32,
    hold: f32,
    message: Option<u64>,
    chars: f32,
}
#[derive(Default)]
pub struct Ui {
    frame: u64,
    dt: f32,
    mouse: Option<Vec2>,
    press: Option<Vec2>,
    release: Option<Vec2>,
    down: bool,
    captured: Option<Id>,
    slots: HashMap<Id, Animation>,
    pub stick: Vec2,
}
struct Response {
    click: bool,
    drag: Option<Vec2>,
    hover: f32,
    shrink: f32,
}

impl Ui {
    pub fn begin(&mut self, input: &Input, delta: f32) {
        self.frame += 1;
        self.dt = delta.clamp(0., 0.25);
        self.mouse = input.pointer();
        (self.press, self.release) = input.pointer_edges();
        self.down = input.down(500);
        if self.mouse.is_none() || self.press.is_some() || (!self.down && self.release.is_none()) {
            self.captured = None;
        }
        if self.mouse.is_none() {
            self.press = None;
            self.release = None;
        }
        if self.frame % 60 == 0 {
            self.slots.retain(|_, v| self.frame - v.last <= 120);
        }
    }
    fn slot(&mut self, id: Id) -> &mut Animation {
        let slot = self.slots.entry(id).or_default();
        slot.last = self.frame;
        slot
    }
    fn interact(&mut self, area: Area, kind: Kind, custom: i64) -> Result<Response> {
        area.validate()?;
        let id = area.id(kind, custom);
        let hit = |p: Vec2| {
            if kind == Kind::Stick {
                p.distance_squared(area.center()) <= (area.size.x * 0.5).powi(2)
            } else {
                area.contains(p)
            }
        };
        if self.captured.is_none() && self.press.is_some_and(hit) {
            self.captured = Some(id);
            self.press = None;
        }
        let owner = self.captured == Some(id);
        let hover = self.mouse.is_some_and(hit) && (owner || self.captured.is_none());
        let click = owner && self.release.is_some_and(hit);
        let drag = if owner {
            self.release.or(self.mouse)
        } else {
            None
        };
        if owner && self.release.is_some() {
            self.captured = None;
        }
        let down = owner && self.down;
        let t = 1. - (-22. * self.dt).exp();
        let anim = self.slot(id);
        anim.hover += (hover as u8 as f32 - anim.hover) * t;
        anim.compression += (down as u8 as f32 - anim.compression) * t;
        Ok(Response {
            click,
            drag,
            hover: anim.hover,
            shrink: anim.compression,
        })
    }
    pub fn button(
        &mut self,
        g: &mut Graphics,
        area: Area,
        title: &str,
        accent: u32,
        id: i64,
    ) -> Result<bool> {
        let r = self.interact(area, Kind::Button, id)?;
        let face = area.inset(area.size.min_element() * 0.046 * r.shrink);
        let fill = geometry::lerp(accent, ICE, 0.24 * r.hover);
        let offset = Vec2::new(0., 4. - 3. * r.shrink);
        rect(
            g,
            Area {
                pos: face.pos + offset,
                ..face
            },
            12.,
            geometry::lerp(accent, INK, 0.66),
            0.,
        )?;
        rect(g, face, 12., fill, 0.)?;
        let font_size = (face.size.y * 0.42).clamp(8., 24.);
        let width = g.fonts.measure(0, title, font_size, 0.)?.x;
        let size = font_size * ((face.size.x - 12.) / width.max(1.)).clamp(0.15, 1.);
        let [red, green, blue, _] = fill.to_be_bytes();
        let dark = (red as u32 * 3 + green as u32 * 6 + blue as u32) < 1330;
        label(
            g,
            title,
            face.center(),
            size.max(1.),
            if dark { ICE } else { INK },
            1,
        )?;
        Ok(r.click)
    }
    pub fn health_bar(
        &mut self,
        g: &mut Graphics,
        area: Area,
        value: f32,
        max: f32,
        color: u32,
        id: i64,
    ) -> Result<()> {
        area.validate()?;
        if !max.is_finite() || max <= 0. || !value.is_finite() {
            return Err("health_bar needs finite health and positive max".into());
        }
        let fraction = (value / max).clamp(0., 1.);
        let dt = self.dt;
        let bar = self.slot(area.id(Kind::Health, id));
        if fraction < bar.hp {
            bar.hold = 0.26
        }
        bar.hp = fraction;
        if bar.hold > 0. {
            bar.hold -= dt
        } else {
            bar.trail = (bar.trail - dt * 0.9).max(0.)
        }
        bar.trail = bar.trail.max(fraction);
        let radius = area.size.y * 0.5;
        rect(g, area, radius, 0x081327FF, 0.)?;
        for (scale, ink) in [(bar.trail, ICE), (fraction, color)] {
            if scale > 0. {
                let mut fill = area;
                fill.size.x *= scale;
                rect(g, fill, radius, ink, 0.)?;
            }
        }
        Ok(())
    }
    pub fn slider(
        &mut self,
        g: &mut Graphics,
        title: &str,
        area: Area,
        value: f32,
        range: std::ops::RangeInclusive<f32>,
        id: i64,
    ) -> Result<f32> {
        let (min, max) = range.into_inner();
        if !(max - min).is_finite() || !value.is_finite() || max <= min {
            return Err("slider needs finite values and min < max".into());
        }
        let r = self.interact(area, Kind::Slider, id)?;
        let progress = if let Some(p) = r.drag {
            (p.x - area.pos.x) / area.size.x
        } else {
            (value.clamp(min, max) - min) / (max - min)
        }
        .clamp(0., 1.);
        let track = Area::new(area.pos.x, area.pos.y + 32., area.size.x, 6.);
        label(g, title, area.pos + Vec2::new(0., 9.), 16., DIM, 0)?;
        rect(g, track, 3., EDGE, 0.)?;
        if progress > 0. {
            rect(
                g,
                Area {
                    size: track.size * Vec2::new(progress, 1.),
                    ..track
                },
                3.,
                TEAL,
                0.,
            )?;
        }
        let p = track.pos + Vec2::new(track.size.x * progress, 3.);
        circle(g, p, 10. + 2. * r.hover, TEAL, 0.)?;
        circle(g, p, 4., INK, 0.)?;
        Ok(if r.drag.is_some() {
            min + progress * (max - min)
        } else {
            value.clamp(min, max)
        })
    }
    pub fn checkbox(
        &mut self,
        g: &mut Graphics,
        title: &str,
        pos: Vec2,
        checked: bool,
        id: i64,
    ) -> Result<bool> {
        let width = g.fonts.measure(0, title, 18., 0.)?.x;
        let r = self.interact(
            Area {
                pos,
                size: Vec2::new(width + 36., 27.),
            },
            Kind::Check,
            id,
        )?;
        let on = checked ^ r.click;
        let box_area = Area {
            pos: pos + Vec2::Y * 2.,
            size: Vec2::splat(22.),
        };
        rect(
            g,
            box_area,
            6.,
            if on {
                TEAL
            } else {
                geometry::lerp(INK, EDGE, r.hover)
            },
            0.,
        )?;
        if on {
            line(
                g,
                pos + Vec2::new(5., 13.),
                pos + Vec2::new(10., 18.),
                INK,
                2.5,
            )?;
            line(
                g,
                pos + Vec2::new(9., 18.),
                pos + Vec2::new(17., 9.),
                INK,
                2.5,
            )?;
        } else {
            rect(g, box_area, 6., EDGE, 1.5)?;
        }
        label(g, title, pos + Vec2::new(33., 13.), 18., ICE, 0)?;
        Ok(on)
    }
    pub fn dialog_box(
        &mut self,
        g: &mut Graphics,
        text: &str,
        area: Area,
        cps: f32,
        id: i64,
    ) -> Result<bool> {
        if !cps.is_finite() || cps < 0. || area.size.min_element() < 32. {
            return Err("dialog needs at least 32 px and a nonnegative speed".into());
        }
        let click = self.interact(area, Kind::Dialog, id)?.click;
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        let message = Some(h.finish());
        let dt = self.dt;
        let anim = self.slot(area.id(Kind::Dialog, id));
        if anim.message != message {
            anim.message = message;
            anim.chars = 0.;
        }
        anim.chars = if click || cps == 0. {
            f32::INFINITY
        } else {
            anim.chars + cps * dt
        };
        let cut = text
            .char_indices()
            .nth(anim.chars as usize)
            .map_or(text.len(), |(i, _)| i);
        let done = cut == text.len();
        panel(g, area, 0x142641FA)?;
        let tail = area.pos + Vec2::new(28., area.size.y - 1.);
        let verts = [tail, tail + Vec2::new(16., 0.), tail + Vec2::new(3., 10.)];
        g.triangles(&verts, 0x142641FF, 1., 0)?;
        let wrap = area.size.x - 30.;
        let mut size = 18.;
        while size > 6. && g.fonts.measure(0, text, size, wrap)?.y > area.size.y - 10. {
            size -= 1.;
        }
        g.text(
            0,
            &text[..cut],
            area.pos + Vec2::new(14., 7.),
            size,
            ICE,
            wrap,
            0,
            0.,
            0,
            Vec2::ZERO,
            0,
        )?;
        if done {
            circle(g, area.pos + area.size - Vec2::splat(10.), 2.5, SUN, 0.)?;
        }
        Ok(done)
    }
    pub fn joystick(
        &mut self,
        g: &mut Graphics,
        center: Vec2,
        radius: f32,
        deadzone: f32,
        id: i64,
    ) -> Result<Vec2> {
        if !(0.0..1.).contains(&deadzone) || radius < 6. {
            return Err("joystick radius must be >= 6 and deadzone in [0, 1)".into());
        }
        let area = Area {
            pos: center - radius,
            size: Vec2::splat(2. * radius),
        };
        let r = self.interact(area, Kind::Stick, id)?;
        let v = if self.down {
            r.drag.map_or(Vec2::ZERO, |p| (p - center) / radius)
        } else {
            Vec2::ZERO
        };
        let v = v.clamp_length_max(1.);
        self.stick = v.normalize_or_zero() * ((v.length() - deadzone) / (1. - deadzone)).max(0.);
        circle(g, center, radius, 0x07142ABB, 0.)?;
        circle(g, center, radius, EDGE, 1.5)?;
        circle(g, center, radius * 0.57, 0x44698977, 1.)?;
        let handle = center + v * radius * 0.70;
        circle(
            g,
            handle,
            radius * 0.29,
            geometry::lerp(EDGE, TEAL, 0.38 + r.hover * 0.45),
            0.,
        )?;
        circle(g, handle, radius * 0.12, ICE, 0.)?;
        Ok(self.stick)
    }
}

pub fn panel(g: &mut Graphics, a: Area, color: u32) -> Result<()> {
    a.validate()?;
    rect(
        g,
        Area {
            pos: a.pos + Vec2::Y * 4.,
            ..a
        },
        16.,
        0x050D1D55,
        0.,
    )?;
    rect(g, a, 16., color, 0.)?;
    rect(
        g,
        a.inset(0.5_f32.min(a.size.min_element() * 0.1)),
        16.,
        0x94B5DF44,
        1.,
    )
}
fn rect(g: &mut Graphics, a: Area, radius: f32, color: u32, stroke: f32) -> Result<()> {
    let vertices = geometry::triangles(
        1,
        &[a.pos, a.size],
        radius.min(a.size.min_element() * 0.5),
        stroke,
        0.,
        Vec2::ONE,
        Vec2::ZERO,
    )?;
    g.triangles(&vertices, color, 1., 0)
}
fn circle(g: &mut Graphics, pos: Vec2, r: f32, color: u32, stroke: f32) -> Result<()> {
    let vertices = geometry::triangles(
        2,
        &[pos, Vec2::splat(r)],
        0.,
        stroke,
        0.,
        Vec2::ONE,
        Vec2::ZERO,
    )?;
    g.triangles(&vertices, color, 1., 0)
}
fn line(g: &mut Graphics, a: Vec2, b: Vec2, color: u32, width: f32) -> Result<()> {
    let vertices = geometry::triangles(4, &[a, b], 0., width, 0., Vec2::ONE, Vec2::ZERO)?;
    g.triangles(&vertices, color, 1., 0)
}
fn label(
    g: &mut Graphics,
    text: &str,
    center: Vec2,
    size: f32,
    color: u32,
    align: u32,
) -> Result<()> {
    let y = g.fonts.measure(0, text, size, 0.)?.y * 0.5;
    g.text(
        0,
        text,
        center - Vec2::Y * y,
        size,
        color,
        0.,
        align,
        0.,
        0,
        Vec2::ZERO,
        0,
    )
}
