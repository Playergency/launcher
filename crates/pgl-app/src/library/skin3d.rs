//! The skin preview in 3D: the player model built from the 64×64 skin texture (six boxes, each
//! with its second layer a little larger), turned by a yaw and a pitch, drawn by our own small
//! CPU rasteriser with a z-buffer into a BGRA picture, every texel a sharp square (nearest
//! neighbour). No Mojang asset and no GPU code: the picture is handed to GPUI as an image.
//!
//! Model space: units are skin pixels, y up, the model's front faces +z (the viewer at yaw 0),
//! the player's right side at −x (on the viewer's left), feet at y = 0, the top of the head at
//! y = 32. A box's texture follows Minecraft's unwrap of a `w × h × d` box from its corner
//! `(u, v)`: top and bottom in the first `d` rows, then right side, front, left side and back
//! in a row, each face's edges meeting its neighbours' as in the net.
//!
//! The cape, when the profile wears one, is one more box ([`cape_box`]) from its own 64×32
//! texture, hung from the shoulders behind the body and turned half round as the game turns it,
//! so its outer side ([`CapeTexture::OUTER`]) is the one seen from behind.

use std::time::{Duration, Instant};

use super::{CapeTexture, SkinModel, SkinTexture};

/// The six parts of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Head,
    Body,
    RightArm,
    LeftArm,
    RightLeg,
    LeftLeg,
    /// The cape, from its own texture ([`cape_box`]).
    Cape,
}

/// The texture's two layers: the base, always opaque, and the second layer over it (hat,
/// jacket, sleeves, trousers), drawn only where its texels are not transparent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Base,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Top,
    Bottom,
    /// The player's right side (−x).
    Right,
    Front,
    /// The player's left side (+x).
    Left,
    Back,
}

impl Face {
    pub const ALL: [Face; 6] = [
        Face::Top,
        Face::Bottom,
        Face::Right,
        Face::Front,
        Face::Left,
        Face::Back,
    ];
}

/// One box of the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelBox {
    pub part: Part,
    pub layer: Layer,
    /// The corner of its unwrap in the texture.
    pub uv: (usize, usize),
    /// Width (x), height (y) and depth (z) in skin pixels.
    pub size: (usize, usize, usize),
    /// Its lowest corner in model space, before `grow`.
    pub min: [f32; 3],
    /// How much larger it is drawn on every side (the second layer stands off the base).
    pub grow: f32,
}

/// The preview's picture, in rem: the whole model fits it at any turn ([`Camera::scale`]),
/// about half a rem a skin pixel.
pub const PICTURE_REM: (f32, f32) = (10.0, 18.0);

/// How much the second layer stands off: the hat half a pixel, the rest a quarter, as in game.
const HAT_GROW: f32 = 0.5;
const LAYER_GROW: f32 = 0.25;

/// The model's twelve boxes, bases first (the slim model's arms are three pixels wide).
pub fn boxes(model: SkinModel) -> Vec<ModelBox> {
    let arm = match model {
        SkinModel::Classic => 4,
        SkinModel::Slim => 3,
    };
    let a = arm as f32;
    // part, base uv, overlay uv, size, min corner.
    let parts = [
        (Part::Head, (0, 0), (32, 0), (8, 8, 8), [-4.0, 24.0, -4.0]),
        (
            Part::Body,
            (16, 16),
            (16, 32),
            (8, 12, 4),
            [-4.0, 12.0, -2.0],
        ),
        (
            Part::RightArm,
            (40, 16),
            (40, 32),
            (arm, 12, 4),
            [-4.0 - a, 12.0, -2.0],
        ),
        (
            Part::LeftArm,
            (32, 48),
            (48, 48),
            (arm, 12, 4),
            [4.0, 12.0, -2.0],
        ),
        (
            Part::RightLeg,
            (0, 16),
            (0, 32),
            (4, 12, 4),
            [-4.0, 0.0, -2.0],
        ),
        (
            Part::LeftLeg,
            (16, 48),
            (0, 48),
            (4, 12, 4),
            [0.0, 0.0, -2.0],
        ),
    ];
    let base = parts.iter().map(|&(part, uv, _, size, min)| ModelBox {
        part,
        layer: Layer::Base,
        uv,
        size,
        min,
        grow: 0.0,
    });
    let over = parts.iter().map(|&(part, _, uv, size, min)| ModelBox {
        part,
        layer: Layer::Overlay,
        uv,
        size,
        min,
        grow: if part == Part::Head {
            HAT_GROW
        } else {
            LAYER_GROW
        },
    });
    base.chain(over).collect()
}

/// The cape's box before its half turn: `10 × 16 × 1` from the texture's corner, in front of the
/// body; [`cape_quad`] turns it about the vertical axis, so it hangs behind the shoulders (y 24
/// down to 8), a little off the jacket layer.
pub fn cape_box() -> ModelBox {
    ModelBox {
        part: Part::Cape,
        layer: Layer::Base,
        uv: (0, 0),
        size: (10, 16, 1),
        min: [-5.0, 8.0, 2.25],
        grow: 0.0,
    }
}

/// One face of the cape's box, turned half round about the vertical axis (x and z mirrored): the
/// face its net calls the front, [`CapeTexture::OUTER`], looks backwards.
pub fn cape_quad(face: Face) -> Quad {
    let q = face_quad(&cape_box(), face);
    let turn = |p: [f32; 3]| [-p[0], p[1], -p[2]];
    Quad {
        origin: turn(q.origin),
        across: turn(q.across),
        down: turn(q.down),
        normal: turn(q.normal),
    }
}

/// The texture rectangle of one face of a box: `(x, y, width, height)`.
pub fn face_rect(b: &ModelBox, face: Face) -> (usize, usize, usize, usize) {
    let (u, v) = b.uv;
    let (w, h, d) = b.size;
    match face {
        Face::Top => (u + d, v, w, d),
        Face::Bottom => (u + d + w, v, w, d),
        Face::Right => (u, v + d, d, h),
        Face::Front => (u + d, v + d, w, h),
        Face::Left => (u + d + w, v + d, d, h),
        Face::Back => (u + 2 * d + w, v + d, w, h),
    }
}

/// A face in model space: where its texture's top-left corner lies (`origin`), and where its
/// top-right (`origin + across`) and bottom-left (`origin + down`) corners do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub origin: [f32; 3],
    pub across: [f32; 3],
    pub down: [f32; 3],
    /// Pointing out of the box.
    pub normal: [f32; 3],
}

/// One face of a box as a [`Quad`]. Each face's texture is laid on it as the net folds: the
/// front read from the front (its left at −x), the back from behind (its left at +x), the
/// right side from the right (its left at the back), the left side from the left (its left
/// at the front), the top from above with its lower edge at the front, the bottom the same way
/// round.
pub fn face_quad(b: &ModelBox, face: Face) -> Quad {
    let g = b.grow;
    let (w, h, d) = (b.size.0 as f32, b.size.1 as f32, b.size.2 as f32);
    let [x0, y0, z0] = [b.min[0] - g, b.min[1] - g, b.min[2] - g];
    let [x1, y1, z1] = [b.min[0] + w + g, b.min[1] + h + g, b.min[2] + d + g];
    let q = |origin: [f32; 3], right: [f32; 3], below: [f32; 3], normal: [f32; 3]| Quad {
        origin,
        across: sub(right, origin),
        down: sub(below, origin),
        normal,
    };
    match face {
        Face::Front => q([x0, y1, z1], [x1, y1, z1], [x0, y0, z1], [0.0, 0.0, 1.0]),
        Face::Back => q([x1, y1, z0], [x0, y1, z0], [x1, y0, z0], [0.0, 0.0, -1.0]),
        Face::Right => q([x0, y1, z0], [x0, y1, z1], [x0, y0, z0], [-1.0, 0.0, 0.0]),
        Face::Left => q([x1, y1, z1], [x1, y1, z0], [x1, y0, z1], [1.0, 0.0, 0.0]),
        Face::Top => q([x0, y1, z0], [x1, y1, z0], [x0, y1, z1], [0.0, 1.0, 0.0]),
        Face::Bottom => q([x0, y0, z0], [x1, y0, z0], [x0, y0, z1], [0.0, -1.0, 0.0]),
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// How the model is looked at and how big the picture is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Turn about the vertical axis, in degrees; positive turns the model's front to the
    /// viewer's right (its left side comes into view).
    pub yaw: f32,
    /// Degrees from above; positive looks down on the model (its top in view).
    pub pitch: f32,
    pub width: u32,
    pub height: u32,
}

/// How far from the middle the model reaches, in skin pixels, turned any way: across (an
/// arm's outer corner with its sleeve, √(8.25² + 2.25²) = 8.55) and up and down (the hat's
/// corner, √(16.5² + 6.36²) = 17.68, 6.36 being its diagonal half-width), with a little room.
const REACH_ACROSS: f32 = 8.9;
const REACH_UP: f32 = 17.8;
/// The model's middle, half its height.
const MIDDLE_Y: f32 = 16.0;

impl Camera {
    /// Device pixels per skin pixel: the whole model fits at any turn.
    pub fn scale(&self) -> f32 {
        (self.width as f32 / (2.0 * REACH_ACROSS)).min(self.height as f32 / (2.0 * REACH_UP))
    }

    /// A model-space point turned to the viewer: `[x, y, z]` with x to the right, y up and z
    /// towards the viewer, about the model's middle.
    pub fn turn(&self, p: [f32; 3]) -> [f32; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let (x, y, z) = (p[0], p[1] - MIDDLE_Y, p[2]);
        // Yaw: the front (+z) goes to +x for a positive turn.
        let (x, z) = (x * cy + z * sy, -x * sy + z * cy);
        // Pitch: the top (+y) comes towards the viewer for a positive one.
        let (y, z) = (y * cp - z * sp, y * sp + z * cp);
        [x, y, z]
    }

    /// Where a model-space point lands in the picture: `[x, y, depth]` in device pixels from
    /// the top-left corner (an orthographic view; depth grows towards the viewer).
    pub fn project(&self, p: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = self.turn(p);
        let k = self.scale();
        [
            self.width as f32 / 2.0 + x * k,
            self.height as f32 / 2.0 - y * k,
            z,
        ]
    }

    /// A direction turned the same way (no move to the middle).
    fn turn_dir(&self, n: [f32; 3]) -> [f32; 3] {
        self.turn([n[0], n[1] + MIDDLE_Y, n[2]])
    }
}

/// How light a face is by where it points once turned: lit from above and the front, so the
/// box reads as a box. Never below 55 %.
fn light(n: [f32; 3]) -> f32 {
    // A light from up, a little left, towards the viewer.
    let l: [f32; 3] = [-0.35, 0.6, 0.72];
    let len = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
    let dot = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / len;
    0.55 + 0.45 * dot.max(0.0)
}

/// The picture: `width × height` pixels, BGRA (GPUI's order), row by row, the model over an
/// opaque `background` (`0xRRGGBB`), with the `cape` on its back when given. With `shade` off
/// every texel keeps its own colour (the tests read texels back from it).
pub fn render(
    tex: &SkinTexture,
    model: SkinModel,
    cape: Option<&CapeTexture>,
    cam: &Camera,
    background: u32,
    shade: bool,
) -> Vec<u8> {
    let (w, h) = (cam.width as usize, cam.height as usize);
    let mut colour = vec![background & 0x00ff_ffff; w * h];
    let mut depth = vec![f32::NEG_INFINITY; w * h];
    let skin = |x, y| tex.at(x, y);
    let cape_texel = |x, y| cape.map_or(0, |c| c.at(x, y));
    let mut parts: Vec<(ModelBox, Face, Quad)> = (boxes(model).into_iter())
        .flat_map(|b| Face::ALL.map(|face| (b, face, face_quad(&b, face))))
        .collect();
    if cape.is_some() {
        parts.extend(Face::ALL.map(|face| (cape_box(), face, cape_quad(face))));
    }
    for (b, face, quad) in parts {
        let n = cam.turn_dir(quad.normal);
        // A face turned away is hidden behind its box (and the layer's inside is not drawn).
        if n[2] <= 1e-4 {
            continue;
        }
        let bright = if shade { light(n) } else { 1.0 };
        let texel: &dyn Fn(usize, usize) -> u32 = if b.part == Part::Cape {
            &cape_texel
        } else {
            &skin
        };
        draw_face(texel, &b, face, &quad, cam, bright, &mut colour, &mut depth);
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for c in colour {
        out.extend_from_slice(&[c as u8, (c >> 8) as u8, (c >> 16) as u8, 0xff]);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_face(
    tex: &dyn Fn(usize, usize) -> u32,
    b: &ModelBox,
    face: Face,
    quad: &Quad,
    cam: &Camera,
    bright: f32,
    colour: &mut [u32],
    depth: &mut [f32],
) {
    let (w, h) = (cam.width as usize, cam.height as usize);
    let (rx, ry, rw, rh) = face_rect(b, face);
    let o = cam.project(quad.origin);
    let add = |a: [f32; 3], e: [f32; 3]| [a[0] + e[0], a[1] + e[1], a[2] + e[2]];
    let a = sub(cam.project(add(quad.origin, quad.across)), o);
    let d = sub(cam.project(add(quad.origin, quad.down)), o);
    // The screen point o + s·a + t·d, solved for s and t (an orthographic view keeps the
    // face a parallelogram, so this is exact).
    let det = a[0] * d[1] - a[1] * d[0];
    if det.abs() < 1e-6 {
        return;
    }
    let corners = [o, add(o, a), add(o, d), add(add(o, a), d)];
    let fold = |f: fn(f32, f32) -> f32, i: usize, start: f32| {
        corners.iter().fold(start, |m, c| f(m, c[i]))
    };
    let x0 = fold(f32::min, 0, f32::INFINITY).floor().max(0.0) as usize;
    let x1 = (fold(f32::max, 0, f32::NEG_INFINITY).ceil().max(0.0) as usize).min(w);
    let y0 = fold(f32::min, 1, f32::INFINITY).floor().max(0.0) as usize;
    let y1 = (fold(f32::max, 1, f32::NEG_INFINITY).ceil().max(0.0) as usize).min(h);
    for py in y0..y1 {
        for px in x0..x1 {
            let (qx, qy) = (px as f32 + 0.5 - o[0], py as f32 + 0.5 - o[1]);
            let s = (qx * d[1] - qy * d[0]) / det;
            let t = (a[0] * qy - a[1] * qx) / det;
            if !(0.0..1.0).contains(&s) || !(0.0..1.0).contains(&t) {
                continue;
            }
            let z = o[2] + s * a[2] + t * d[2];
            let at = py * w + px;
            if z <= depth[at] {
                continue;
            }
            let tx = rx + ((s * rw as f32) as usize).min(rw - 1);
            let ty = ry + ((t * rh as f32) as usize).min(rh - 1);
            let texel = tex(tx, ty);
            // The base is opaque whatever its alpha says (as in game); the second layer only
            // where it has something.
            if b.layer == Layer::Overlay && texel >> 24 == 0 {
                continue;
            }
            depth[at] = z;
            colour[at] = scaled(texel, bright);
        }
    }
}

fn scaled(argb: u32, by: f32) -> u32 {
    if by >= 1.0 {
        return argb & 0x00ff_ffff;
    }
    let c = |shift: u32| ((((argb >> shift) & 0xff) as f32 * by) as u32).min(255) << shift;
    c(16) | c(8) | c(0)
}

// ---- turning it ----

/// The yaw and pitch the preview opens with: three quarters from the front, a little from
/// above, so front and side are both in view.
pub const START_YAW: f32 = -30.0;
pub const START_PITCH: f32 = 12.0;
/// The turn Skórka's cape list opens with: three-quarters from behind, where the cape hangs.
pub const CAPE_YAW: f32 = 150.0;
pub const PITCH_LIMIT: (f32, f32) = (-25.0, 35.0);
/// The idle spin, in degrees a second.
pub const IDLE_SPEED: f32 = 24.0;
/// The right stick held all the way, in degrees a second.
pub const STICK_SPEED: (f32, f32) = (180.0, 90.0);
/// A drag, in degrees per logical pixel.
pub const DRAG_SPEED: (f32, f32) = (0.6, 0.4);
/// How long after the last stick or drag the idle spin comes back.
pub const RESUME_AFTER: Duration = Duration::from_secs(2);
/// The idle spin's frame rate (a slow turn needs few frames; light on the Deck), and the
/// rate while the stick or a drag turns it.
pub const IDLE_FRAME: Duration = Duration::from_millis(1000 / 15);
pub const ACTIVE_FRAME: Duration = Duration::from_millis(1000 / 30);
/// The right stick's full deflection as the pad thread reports it (`PadEvent::Look`).
pub const STICK_FULL: f32 = 20.0;

/// Degrees one key press turns the model ([`SkinView::nudge`]).
pub const KEY_TURN: f32 = 30.0;

/// The preview's turn and what turns it.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinView {
    pub yaw: f32,
    pub pitch: f32,
    /// The right stick, −20..20 each way (x right, y up), 0 at rest.
    pub stick: [i8; 2],
    pub dragging: bool,
    /// The last stick or drag: the idle spin waits [`RESUME_AFTER`] from it.
    touched: Option<Instant>,
    /// The last frame, to count the time a frame covers.
    last: Option<Instant>,
}

impl Default for SkinView {
    fn default() -> Self {
        Self {
            yaw: START_YAW,
            pitch: START_PITCH,
            stick: [0, 0],
            dragging: false,
            touched: None,
            last: None,
        }
    }
}

impl SkinView {
    /// Whether something turns it by hand now (the stick held, a drag).
    pub fn held(&self) -> bool {
        self.stick != [0, 0] || self.dragging
    }

    /// How long until the next frame is worth drawing.
    pub fn frame_interval(&self) -> Duration {
        if self.held() {
            ACTIVE_FRAME
        } else {
            IDLE_FRAME
        }
    }

    /// The right stick moved.
    pub fn stick(&mut self, xy: [i8; 2], now: Instant) {
        self.stick = xy;
        self.touched = Some(now);
    }

    /// The mouse dragged by `dx`, `dy` logical pixels (a drag ends with `dragging` false).
    pub fn drag(&mut self, dx: f32, dy: f32, dragging: bool, now: Instant) {
        self.yaw = wrap(self.yaw + dx * DRAG_SPEED.0);
        self.pitch = (self.pitch + dy * DRAG_SPEED.1).clamp(PITCH_LIMIT.0, PITCH_LIMIT.1);
        self.dragging = dragging;
        self.touched = Some(now);
    }

    /// A key's turn (Left or Right at the end of a row on Skórka; audit item 28): one [`KEY_TURN`] step that way, and
    /// the idle spin waits as after a drag.
    pub fn nudge(&mut self, right: bool, now: Instant) {
        self.yaw = wrap(self.yaw + if right { KEY_TURN } else { -KEY_TURN });
        self.touched = Some(now);
    }

    /// One frame at `now`: the stick turns it at its speed, otherwise the idle spin once
    /// nothing has touched it for [`RESUME_AFTER`]. A frame covers at most a quarter second
    /// (the first one none), so a stall does not jump it round.
    pub fn frame(&mut self, now: Instant) {
        let dt = self.last.map_or(0.0, |l| {
            now.saturating_duration_since(l).as_secs_f32().min(0.25)
        });
        self.last = Some(now);
        if self.stick != [0, 0] {
            let (sx, sy) = (
                f32::from(self.stick[0]) / STICK_FULL,
                f32::from(self.stick[1]) / STICK_FULL,
            );
            self.yaw = wrap(self.yaw + sx * STICK_SPEED.0 * dt);
            // Stick up looks from above.
            self.pitch = (self.pitch + sy * STICK_SPEED.1 * dt).clamp(PITCH_LIMIT.0, PITCH_LIMIT.1);
            self.touched = Some(now);
        } else if !self.dragging
            && self
                .touched
                .is_none_or(|t| now.saturating_duration_since(t) >= RESUME_AFTER)
        {
            self.yaw = wrap(self.yaw + IDLE_SPEED * dt);
        }
    }

    /// A frame clock that stopped: the next frame starts counting again (the page was left).
    pub fn pause(&mut self) {
        self.last = None;
        self.dragging = false;
        self.stick = [0, 0];
    }
}

/// Degrees into −180..180.
fn wrap(deg: f32) -> f32 {
    let d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d.is_finite() { d } else { 0.0 }
}

/// What the picture depends on: a new one is drawn only when this changes (the angles kept to
/// a quarter degree, finer than a texel moves).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureKey {
    pub skin: String,
    /// The worn cape's id (`None`: no cape drawn).
    pub cape: Option<String>,
    pub model: SkinModel,
    pub yaw: i32,
    pub pitch: i32,
    pub width: u32,
    pub height: u32,
}

impl PictureKey {
    pub fn new(
        skin: &str,
        cape: Option<&str>,
        model: SkinModel,
        view: &SkinView,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            skin: skin.to_string(),
            cape: cape.map(str::to_string),
            model,
            yaw: (view.yaw * 4.0).round() as i32,
            pitch: (view.pitch * 4.0).round() as i32,
            width,
            height,
        }
    }

    pub fn camera(&self) -> Camera {
        Camera {
            yaw: self.yaw as f32 / 4.0,
            pitch: self.pitch as f32 / 4.0,
            width: self.width,
            height: self.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::front_view;

    fn find(model: SkinModel, part: Part, layer: Layer) -> ModelBox {
        boxes(model)
            .into_iter()
            .find(|b| b.part == part && b.layer == layer)
            .expect("box")
    }

    /// Every face of every box comes from its own region of the 64×64 layout.
    #[test]
    fn every_face_of_every_box_comes_from_its_region() {
        use Face::*;
        use Layer::*;
        use Part::*;
        type Row = (SkinModel, Part, Layer, [(usize, usize, usize, usize); 6]);
        // Top, bottom, right, front, left, back.
        let classic = SkinModel::Classic;
        let slim = SkinModel::Slim;
        let table: [Row; 14] = [
            (
                classic,
                Head,
                Base,
                [
                    (8, 0, 8, 8),
                    (16, 0, 8, 8),
                    (0, 8, 8, 8),
                    (8, 8, 8, 8),
                    (16, 8, 8, 8),
                    (24, 8, 8, 8),
                ],
            ),
            (
                classic,
                Head,
                Overlay,
                [
                    (40, 0, 8, 8),
                    (48, 0, 8, 8),
                    (32, 8, 8, 8),
                    (40, 8, 8, 8),
                    (48, 8, 8, 8),
                    (56, 8, 8, 8),
                ],
            ),
            (
                classic,
                Body,
                Base,
                [
                    (20, 16, 8, 4),
                    (28, 16, 8, 4),
                    (16, 20, 4, 12),
                    (20, 20, 8, 12),
                    (28, 20, 4, 12),
                    (32, 20, 8, 12),
                ],
            ),
            (
                classic,
                Body,
                Overlay,
                [
                    (20, 32, 8, 4),
                    (28, 32, 8, 4),
                    (16, 36, 4, 12),
                    (20, 36, 8, 12),
                    (28, 36, 4, 12),
                    (32, 36, 8, 12),
                ],
            ),
            (
                classic,
                RightArm,
                Base,
                [
                    (44, 16, 4, 4),
                    (48, 16, 4, 4),
                    (40, 20, 4, 12),
                    (44, 20, 4, 12),
                    (48, 20, 4, 12),
                    (52, 20, 4, 12),
                ],
            ),
            (
                classic,
                RightArm,
                Overlay,
                [
                    (44, 32, 4, 4),
                    (48, 32, 4, 4),
                    (40, 36, 4, 12),
                    (44, 36, 4, 12),
                    (48, 36, 4, 12),
                    (52, 36, 4, 12),
                ],
            ),
            (
                classic,
                LeftArm,
                Base,
                [
                    (36, 48, 4, 4),
                    (40, 48, 4, 4),
                    (32, 52, 4, 12),
                    (36, 52, 4, 12),
                    (40, 52, 4, 12),
                    (44, 52, 4, 12),
                ],
            ),
            (
                classic,
                LeftArm,
                Overlay,
                [
                    (52, 48, 4, 4),
                    (56, 48, 4, 4),
                    (48, 52, 4, 12),
                    (52, 52, 4, 12),
                    (56, 52, 4, 12),
                    (60, 52, 4, 12),
                ],
            ),
            (
                classic,
                RightLeg,
                Base,
                [
                    (4, 16, 4, 4),
                    (8, 16, 4, 4),
                    (0, 20, 4, 12),
                    (4, 20, 4, 12),
                    (8, 20, 4, 12),
                    (12, 20, 4, 12),
                ],
            ),
            (
                classic,
                RightLeg,
                Overlay,
                [
                    (4, 32, 4, 4),
                    (8, 32, 4, 4),
                    (0, 36, 4, 12),
                    (4, 36, 4, 12),
                    (8, 36, 4, 12),
                    (12, 36, 4, 12),
                ],
            ),
            (
                classic,
                LeftLeg,
                Base,
                [
                    (20, 48, 4, 4),
                    (24, 48, 4, 4),
                    (16, 52, 4, 12),
                    (20, 52, 4, 12),
                    (24, 52, 4, 12),
                    (28, 52, 4, 12),
                ],
            ),
            (
                classic,
                LeftLeg,
                Overlay,
                [
                    (4, 48, 4, 4),
                    (8, 48, 4, 4),
                    (0, 52, 4, 12),
                    (4, 52, 4, 12),
                    (8, 52, 4, 12),
                    (12, 52, 4, 12),
                ],
            ),
            // Slim arms: three wide, so the left side and the back move one column in.
            (
                slim,
                RightArm,
                Base,
                [
                    (44, 16, 3, 4),
                    (47, 16, 3, 4),
                    (40, 20, 4, 12),
                    (44, 20, 3, 12),
                    (47, 20, 4, 12),
                    (51, 20, 3, 12),
                ],
            ),
            (
                slim,
                LeftArm,
                Overlay,
                [
                    (52, 48, 3, 4),
                    (55, 48, 3, 4),
                    (48, 52, 4, 12),
                    (52, 52, 3, 12),
                    (55, 52, 4, 12),
                    (59, 52, 3, 12),
                ],
            ),
        ];
        for (model, part, layer, rects) in table {
            let b = find(model, part, layer);
            for (face, want) in [Top, Bottom, Right, Front, Left, Back]
                .into_iter()
                .zip(rects)
            {
                assert_eq!(
                    face_rect(&b, face),
                    want,
                    "{model:?} {part:?} {layer:?} {face:?}"
                );
            }
        }
        // No texel is claimed by two faces, and every face lies inside the texture.
        for model in [classic, slim] {
            let mut owner = vec![None; 64 * 64];
            for b in boxes(model) {
                for face in Face::ALL {
                    let (x, y, w, h) = face_rect(&b, face);
                    assert!(x + w <= 64 && y + h <= 64);
                    for yy in y..y + h {
                        for xx in x..x + w {
                            let cell = &mut owner[yy * 64 + xx];
                            assert!(
                                cell.is_none(),
                                "{model:?} {:?} {face:?} at {xx},{yy}",
                                b.part
                            );
                            *cell = Some((b.part, face));
                        }
                    }
                }
            }
        }
    }

    /// Every texel a colour of its own: its position, so a drawn pixel says where it came from.
    fn coded() -> SkinTexture {
        let mut t = SkinTexture::blank();
        for y in 0..64 {
            for x in 0..64 {
                t.0[y * 64 + x] = 0xff00_0000 | (x as u32) << 16 | (y as u32) << 8 | 0x80;
            }
        }
        t
    }

    fn base_only(model: SkinModel) -> SkinTexture {
        let mut t = coded();
        for b in boxes(model).iter().filter(|b| b.layer == Layer::Overlay) {
            for face in Face::ALL {
                let (x, y, w, h) = face_rect(b, face);
                t.fill(x, y, w, h, 0);
            }
        }
        t
    }

    fn pixel(img: &[u8], cam: &Camera, x: usize, y: usize) -> u32 {
        let i = (y * cam.width as usize + x) * 4;
        u32::from(img[i + 2]) << 16 | u32::from(img[i + 1]) << 8 | u32::from(img[i])
    }

    /// The texel a pixel shows, from the coded texture; `None` for the background.
    fn texel(img: &[u8], cam: &Camera, x: usize, y: usize) -> Option<(usize, usize)> {
        let p = pixel(img, cam, x, y);
        (p & 0xff == 0x80).then_some(((p >> 16) as usize, ((p >> 8) & 0xff) as usize))
    }

    /// Where a model point lands, as a pixel index.
    fn at(cam: &Camera, p: [f32; 3]) -> (usize, usize) {
        let [x, y, _] = cam.project(p);
        (x as usize, y as usize)
    }

    #[test]
    fn the_projection_turns_and_fits() {
        let cam = Camera {
            yaw: 0.0,
            pitch: 0.0,
            width: 178,
            height: 356,
        };
        let k = cam.scale();
        assert!((k - 10.0).abs() < 1e-4, "{k}");
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
        // The model's middle is the picture's; up is up, the player's right is on the left.
        assert!(near(cam.project([0.0, 16.0, 0.0]), [89.0, 178.0, 0.0]));
        assert!(near(cam.project([-4.0, 32.0, 4.0]), [49.0, 18.0, 4.0]));
        // Turned 90°: the front goes to the viewer's right, the right side faces the viewer.
        let side = Camera { yaw: 90.0, ..cam };
        assert!(near(side.project([0.0, 16.0, 4.0]), [129.0, 178.0, 0.0]));
        assert!(near(side.project([-4.0, 16.0, 0.0]), [89.0, 178.0, 4.0]));
        // From above: the top comes towards the viewer, the front goes down the picture.
        let above = Camera { pitch: 30.0, ..cam };
        let [_, y, z] = above.turn([0.0, 17.0, 0.0]);
        assert!(z > 0.0 && y < 1.0);
        assert!(above.project([0.0, 16.0, 4.0])[1] > 178.0);
        // Every corner of every box stays inside the picture at any turn within the limits.
        for model in [SkinModel::Classic, SkinModel::Slim] {
            for yaw in (-180..180).step_by(15) {
                for pitch in [PITCH_LIMIT.0, 0.0, PITCH_LIMIT.1] {
                    let cam = Camera {
                        yaw: yaw as f32,
                        pitch,
                        width: 120,
                        height: 200,
                    };
                    for b in boxes(model) {
                        for face in Face::ALL {
                            let q = face_quad(&b, face);
                            let [x, y, _] = cam.project(q.origin);
                            assert!(
                                (0.0..=120.0).contains(&x) && (0.0..=200.0).contains(&y),
                                "{yaw} {pitch} {x} {y} {:?} {face:?}",
                                b.part
                            );
                        }
                    }
                }
            }
        }
    }

    /// Straight from the front the picture is the flat front cut from the texture, texel for
    /// texel, both models.
    #[test]
    fn from_the_front_it_is_the_flat_front() {
        for model in [SkinModel::Classic, SkinModel::Slim] {
            let tex = base_only(model);
            let flat = front_view(&tex, model);
            let cam = Camera {
                yaw: 0.0,
                pitch: 0.0,
                width: 178,
                height: 356,
            };
            let img = render(&tex, model, None, &cam, 0, false);
            let k = cam.scale();
            let arm = flat[0].len() as f32 / 2.0;
            let mut checked = 0;
            for (row, line) in flat.iter().enumerate() {
                for (col, want) in line.iter().enumerate() {
                    // The middle of that texel on screen.
                    let x = (col as f32 + 0.5 - arm) * k + 89.0;
                    let y = (row as f32 + 0.5) * k + 18.0;
                    let got = pixel(&img, &cam, x as usize, y as usize);
                    match want {
                        Some(argb) => assert_eq!(got, argb & 0xff_ffff, "{model:?} {col},{row}"),
                        None => assert_eq!(got, 0, "{model:?} {col},{row}"),
                    }
                    checked += 1;
                }
            }
            assert_eq!(checked, flat.len() * flat[0].len());
        }
    }

    /// From behind the back faces show, mirrored as the net folds: the body's back starts at
    /// its own left column, which is on the viewer's left once turned round.
    #[test]
    fn from_behind_and_from_the_side_the_right_faces_show() {
        let model = SkinModel::Classic;
        let tex = base_only(model);
        let back = Camera {
            yaw: 180.0,
            pitch: 0.0,
            width: 178,
            height: 356,
        };
        let img = render(&tex, model, None, &back, 0, false);
        // The body's top row: the back's first texel at the viewer's left (+x), last at the right.
        let (x, y) = at(&back, [3.5, 23.5, -2.0]);
        assert_eq!(texel(&img, &back, x, y), Some((32, 20)));
        let (x, y) = at(&back, [-3.5, 23.5, -2.0]);
        assert_eq!(texel(&img, &back, x, y), Some((39, 20)));
        // The head's back, bottom right as seen from behind.
        let (x, y) = at(&back, [-3.5, 24.5, -4.0]);
        assert_eq!(texel(&img, &back, x, y), Some((31, 15)));
        // The player's right arm is on the viewer's right from behind: its back face.
        let (x, y) = at(&back, [-6.0, 20.0, -2.0]);
        let (tx, ty) = texel(&img, &back, x, y).expect("arm");
        assert!(
            (52..56).contains(&tx) && (20..32).contains(&ty),
            "{tx},{ty}"
        );

        // Turned 90°: the player's right side, its back edge on the left.
        let side = Camera { yaw: 90.0, ..back };
        let img = render(&tex, model, None, &side, 0, false);
        let (x, y) = at(&side, [-4.0, 31.5, -3.5]);
        assert_eq!(texel(&img, &side, x, y), Some((0, 8)));
        let (x, y) = at(&side, [-4.0, 31.5, 3.5]);
        assert_eq!(texel(&img, &side, x, y), Some((7, 8)));
        // The right arm's outer side covers the body there.
        let (x, y) = at(&side, [-8.0, 23.5, 0.5]);
        assert_eq!(texel(&img, &side, x, y), Some((42, 20)));
        // Turned the other way: the left side, its front edge on the left.
        let other = Camera { yaw: -90.0, ..back };
        let img = render(&tex, model, None, &other, 0, false);
        let (x, y) = at(&other, [4.0, 31.5, 3.5]);
        assert_eq!(texel(&img, &other, x, y), Some((16, 8)));

        // From above: the top of the head, its lower edge at the front.
        let above = Camera {
            yaw: 0.0,
            pitch: 35.0,
            ..back
        };
        let img = render(&tex, model, None, &above, 0, false);
        let (x, y) = at(&above, [-3.5, 32.0, -3.5]);
        assert_eq!(texel(&img, &above, x, y), Some((8, 0)));
        let (x, y) = at(&above, [3.5, 32.0, 3.5]);
        assert_eq!(texel(&img, &above, x, y), Some((15, 7)));
        // From below: the soles.
        let below = Camera {
            yaw: 0.0,
            pitch: -25.0,
            ..back
        };
        let img = render(&tex, model, None, &below, 0, false);
        let (x, y) = at(&below, [-2.0, 0.0, 0.0]);
        let (tx, ty) = texel(&img, &below, x, y).expect("sole");
        assert!((8..12).contains(&tx) && (16..20).contains(&ty), "{tx},{ty}");
    }

    /// The second layer stands over the base and past its edge; where it is transparent the
    /// base shows.
    #[test]
    fn the_second_layer_covers_the_base_where_it_has_texels() {
        let model = SkinModel::Classic;
        let mut tex = base_only(model);
        // The hat's front only on its top half.
        tex.fill(40, 8, 8, 4, 0xff12_3456);
        let cam = Camera {
            yaw: 0.0,
            pitch: 0.0,
            width: 178,
            height: 356,
        };
        let img = render(&tex, model, None, &cam, 0, false);
        let (x, y) = at(&cam, [0.5, 30.5, 4.0]);
        assert_eq!(pixel(&img, &cam, x, y), 0x12_3456, "the hat over the face");
        let (x, y) = at(&cam, [0.5, 25.5, 4.0]);
        assert_eq!(
            texel(&img, &cam, x, y),
            Some((12, 14)),
            "the face under no hat"
        );
        // Half a pixel past the head's side, at the hat's height: still the hat.
        let (x, y) = at(&cam, [4.3, 30.5, 4.0]);
        assert_eq!(pixel(&img, &cam, x, y), 0x12_3456);
        let (x, y) = at(&cam, [4.3, 25.5, 4.0]);
        assert_eq!(pixel(&img, &cam, x, y), 0, "nothing beside the face");
    }

    #[test]
    fn the_view_spins_idle_and_follows_the_stick_and_the_mouse() {
        let t0 = Instant::now();
        let s = |secs: f32| t0 + Duration::from_secs_f32(secs);
        let mut v = SkinView::default();
        assert_eq!((v.yaw, v.pitch), (START_YAW, START_PITCH));
        assert_eq!(v.frame_interval(), IDLE_FRAME);
        v.frame(s(0.0));
        assert_eq!(v.yaw, START_YAW, "the first frame covers no time");
        v.frame(s(1.0));
        assert!(
            (v.yaw - (START_YAW + IDLE_SPEED * 0.25)).abs() < 1e-3,
            "a stall moves a quarter second"
        );
        v.frame(s(1.1));
        let yaw = v.yaw;
        // The stick full right for half a second, then let go: no idle spin for two seconds.
        v.stick([20, 0], s(1.1));
        assert_eq!(v.frame_interval(), ACTIVE_FRAME);
        v.frame(s(1.35));
        v.frame(s(1.6));
        assert!(
            (v.yaw - (yaw + STICK_SPEED.0 * 0.5)).abs() < 1e-2,
            "{}",
            v.yaw
        );
        v.stick([0, 0], s(1.6));
        let held = v.yaw;
        v.frame(s(1.8));
        v.frame(s(3.5));
        assert_eq!(v.yaw, held, "waits after the stick");
        v.frame(s(3.6));
        v.frame(s(3.7));
        assert!(v.yaw > held, "spins again");
        // Stick up looks from above, to the limit.
        v.stick([0, 20], s(4.0));
        for i in 1..20 {
            v.frame(s(4.0 + i as f32 * 0.2));
        }
        assert_eq!(v.pitch, PITCH_LIMIT.1);
        // A drag turns it at once and stops the spin while held.
        v.stick([0, 0], s(8.0));
        let yaw = v.yaw;
        v.drag(10.0, -1000.0, true, s(8.0));
        assert!((v.yaw - wrap(yaw + 10.0 * DRAG_SPEED.0)).abs() < 1e-3);
        assert_eq!(v.pitch, PITCH_LIMIT.0);
        let yaw = v.yaw;
        v.frame(s(11.0));
        v.frame(s(11.1));
        assert_eq!(v.yaw, yaw, "no spin under a held drag");
        v.drag(0.0, 0.0, false, s(11.1));
        v.frame(s(13.2));
        v.frame(s(13.3));
        assert!(v.yaw != yaw);
        // Round and round stays within −180..180.
        assert_eq!(wrap(190.0), -170.0);
        assert_eq!(wrap(-190.0), 170.0);
        assert_eq!(wrap(f32::NAN), 0.0);
    }

    /// The cape hangs behind the shoulders with its outer side ([`CapeTexture::OUTER`]) seen from behind, read the
    /// right way round (its first column at the viewer's left), covering the body's back; from the front it is
    /// hidden behind the body, and without one the back is the skin's.
    #[test]
    fn the_capes_outer_side_is_seen_from_behind() {
        let model = SkinModel::Classic;
        let tex = base_only(model);
        let mut cape = CapeTexture::blank();
        for y in 0..CapeTexture::HEIGHT {
            for x in 0..CapeTexture::WIDTH {
                cape.fill(x, y, 1, 1, 0xff00_0040 | (x as u32) << 16 | (y as u32) << 8);
            }
        }
        let cape_texel = |img: &[u8], cam: &Camera, x, y| {
            let p = pixel(img, cam, x, y);
            (p & 0xff == 0x40).then_some(((p >> 16) as usize, ((p >> 8) & 0xff) as usize))
        };
        let back = Camera {
            yaw: 180.0,
            pitch: 0.0,
            width: 178,
            height: 356,
        };
        let img = render(&tex, model, Some(&cape), &back, 0, false);
        let (ox, oy, ow, oh) = CapeTexture::OUTER;
        let (x, y) = at(&back, [4.5, 23.5, -3.25]);
        assert_eq!(cape_texel(&img, &back, x, y), Some((ox, oy)));
        let (x, y) = at(&back, [-4.5, 8.5, -3.25]);
        assert_eq!(
            cape_texel(&img, &back, x, y),
            Some((ox + ow - 1, oy + oh - 1))
        );
        // The body's back is under it: no skin texel in the cape's middle.
        let (x, y) = at(&back, [0.0, 18.0, -3.25]);
        assert!(texel(&img, &back, x, y).is_none());
        // Without a cape the same point is the body's back.
        let bare = render(&tex, model, None, &back, 0, false);
        assert!(texel(&bare, &back, x, y).is_some());
        // From the front: the body, never the cape.
        let front = Camera { yaw: 0.0, ..back };
        let img = render(&tex, model, Some(&cape), &front, 0, false);
        let (x, y) = at(&front, [0.0, 18.0, 2.0]);
        assert!(texel(&img, &front, x, y).is_some());
        // Over the torso and arms (y 12–24) nothing of the cape shows from the front; below the arms its edges do,
        // beside the legs, as in game (it is 10 wide, the legs 8).
        for y in [13.0, 18.0, 23.0] {
            for x in [-7.5, -4.5, 0.0, 4.5, 7.5] {
                let (px, py) = at(&front, [x, y, 2.0]);
                assert!(cape_texel(&img, &front, px, py).is_none(), "{x},{y}");
            }
        }
        let (px, py) = at(&front, [4.5, 9.0, 2.0]);
        assert!(cape_texel(&img, &front, px, py).is_some());
        // Turned any way, the cape stays inside the picture (its reach is the model's).
        for yaw in (0..360).step_by(15) {
            for pitch in [PITCH_LIMIT.0, 0.0, PITCH_LIMIT.1] {
                let cam = Camera {
                    yaw: yaw as f32,
                    pitch,
                    ..back
                };
                for face in Face::ALL {
                    let q = cape_quad(face);
                    for p in [q.origin, add3(q.origin, q.across), add3(q.origin, q.down)] {
                        let [x, y, _] = cam.project(p);
                        assert!(
                            x >= 0.0 && y >= 0.0 && x <= cam.width as f32 && y <= cam.height as f32
                        );
                    }
                }
            }
        }
    }

    fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
    }

    /// A new picture only when the skin, the model, the size or the angle (to a quarter
    /// degree) changes.
    #[test]
    fn the_picture_is_drawn_again_only_when_something_shown_changes() {
        let mut v = SkinView::default();
        let key = |v: &SkinView| PictureKey::new("knight", None, SkinModel::Classic, v, 120, 200);
        let first = key(&v);
        v.yaw += 0.1;
        assert_eq!(key(&v), first);
        v.yaw += 0.2;
        assert_ne!(key(&v), first);
        assert_ne!(
            PictureKey::new(
                "miner",
                None,
                SkinModel::Classic,
                &SkinView::default(),
                120,
                200
            ),
            first
        );
        assert_ne!(
            PictureKey::new(
                "knight",
                None,
                SkinModel::Slim,
                &SkinView::default(),
                120,
                200
            ),
            first
        );
        assert_ne!(
            PictureKey::new(
                "knight",
                None,
                SkinModel::Classic,
                &SkinView::default(),
                121,
                200
            ),
            first
        );
        assert_ne!(
            PictureKey::new(
                "knight",
                Some("c-1"),
                SkinModel::Classic,
                &SkinView::default(),
                120,
                200
            ),
            first,
            "a cape put on or taken off draws again"
        );
        assert_eq!(first.camera().yaw, START_YAW);
    }
}
