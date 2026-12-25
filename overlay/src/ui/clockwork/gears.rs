use gtk::{cairo, gdk, glib, graphene, prelude::*};
use std::cell::{Cell, RefCell};
use std::f64::consts::{PI, TAU};
use std::hash::{BuildHasher, Hash, RandomState};
use std::sync::OnceLock;
use std::time::Instant;

type Color = (f64, f64, f64);

fn session_hash(key: impl Hash) -> u64 {
    static HASHER: OnceLock<RandomState> = OnceLock::new();
    HASHER.get_or_init(RandomState::new).hash_one(key)
}

struct Random {
    stream: u64,
    index: u64,
}

impl Random {
    fn new(name: impl Hash) -> Self {
        Self {
            stream: session_hash(name),
            index: 0,
        }
    }

    fn between(&mut self, min: f64, max: f64) -> f64 {
        // Use the 53 bits f64 can represent exactly to sample [0, 1).
        let bits = session_hash((self.stream, self.index)) >> 11;
        self.index += 1;
        min + (max - min) * bits as f64 / (1_u64 << 53) as f64
    }
}

fn mix_color(warm: Color, cool: Color, tone: f64) -> Color {
    let mix = |a, b| a + (b - a) * tone;
    (
        mix(warm.0, cool.0),
        mix(warm.1, cool.1),
        mix(warm.2, cool.2),
    )
}

// All options satisfy the assembly condition for three equally spaced planets.
const PLANETARY_SIZES: [(u16, u16); 6] =
    [(15, 12), (18, 12), (21, 12), (24, 12), (18, 15), (24, 15)];

fn planetary_sizes() -> (u16, u16) {
    PLANETARY_SIZES[(session_hash("planetary sizes") % PLANETARY_SIZES.len() as u64) as usize]
}

#[derive(Clone, Copy)]
enum WireInk {
    Palette,
    Single(Color),
}

#[derive(Clone, Copy)]
struct Paint {
    face: Color,
    hub: Color,
    opacity: f64,
    wire: Option<Color>,
}

#[derive(Clone, Copy)]
struct GearStyle {
    warm: Color,
    cool: Color,
    denied: Color,
    glow: bool,
    idle: bool,
    wire: Option<WireInk>,
}

impl From<&crate::config::Clockwork> for GearStyle {
    fn from(config: &crate::config::Clockwork) -> Self {
        use crate::config::CogStyle;

        let wire = (config.cog_style == CogStyle::Wireframe).then(|| {
            if let Some(color) = config.wire_color {
                WireInk::Single(color.rgb())
            } else if config.wire_palette {
                WireInk::Palette
            } else {
                WireInk::Single((0.82, 0.82, 0.82))
            }
        });
        Self {
            warm: config.colors.gear_warm.rgb(),
            cool: config.colors.gear_cool.rgb(),
            denied: config.colors.denied.rgb(),
            glow: wire.is_none() && config.elements.gear_glow,
            idle: config.gears_idle,
            wire,
        }
    }
}

impl GearStyle {
    fn paint(self, face: Color, hub: Color, opacity: f64) -> Paint {
        Paint {
            face,
            hub,
            opacity,
            wire: self.wire_ink(face),
        }
    }

    fn wire_ink(self, face: Color) -> Option<Color> {
        self.wire.map(|ink| match ink {
            WireInk::Palette => face,
            WireInk::Single(color) => color,
        })
    }
}

#[derive(Clone, Copy)]
struct Step {
    from: f64,
    rest: f64,
    turn: f64,
    duration_scale: f64,
    blocked: bool,
    started: Instant,
}

impl Step {
    fn duration(self) -> f64 {
        0.32 * self.duration_scale
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AuthEffect {
    Idle,
    Checking,
    Denied,
}

type Wake = Box<dyn Fn() -> bool>;

pub(in crate::ui) struct Drive {
    origin: Instant,
    reaction_strength: f64,
    reaction_duration: f64,
    step: Cell<Option<Step>>,
    auth: Cell<AuthEffect>,
    has_input: Cell<bool>,
    clearing: Cell<bool>,
    scene_wakes: RefCell<Vec<Wake>>,
    dial_wakes: RefCell<Vec<Wake>>,
}

impl Drive {
    pub(super) fn new(config: &crate::config::Clockwork) -> Self {
        Self {
            origin: Instant::now(),
            reaction_strength: config.reaction_strength,
            reaction_duration: config.reaction_duration,
            step: Cell::new(None),
            auth: Cell::new(AuthEffect::Idle),
            has_input: Cell::new(false),
            clearing: Cell::new(false),
            scene_wakes: RefCell::default(),
            dial_wakes: RefCell::default(),
        }
    }

    pub(super) fn on_change(&self, dial: bool, wake: impl Fn() -> bool + 'static) {
        let wakes = if dial {
            &self.dial_wakes
        } else {
            &self.scene_wakes
        };
        wakes.borrow_mut().push(Box::new(wake));
    }

    pub(super) fn is_moving(&self, dial: bool) -> bool {
        (dial && self.auth.get() == AuthEffect::Checking)
            || (self.reaction_strength > 0.
                && self
                    .step
                    .get()
                    .is_some_and(|step| step.started.elapsed().as_secs_f64() < step.duration()))
    }

    fn set_auth(&self, effect: AuthEffect) {
        if self.auth.replace(effect) != effect {
            self.dial_wakes.borrow_mut().retain(|wake| wake());
        }
    }

    pub(in crate::ui) fn set_checking(&self, checking: bool) {
        self.set_auth(if checking {
            AuthEffect::Checking
        } else {
            AuthEffect::Idle
        });
    }

    pub(in crate::ui) fn deny(&self) {
        self.set_auth(AuthEffect::Denied);
    }

    pub(super) fn elapsed(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    pub(super) fn set_has_input(&self, has_input: bool) {
        if self.has_input.replace(has_input) != has_input {
            self.dial_wakes.borrow_mut().retain(|wake| wake());
        }
    }

    pub(in crate::ui) fn clear_password(&self, entry: &gtk::Entry) {
        if entry.text().is_empty() {
            self.shake_blocked();
            return;
        }
        self.clearing.set(true);
        entry.set_text("");
        self.clearing.set(false);
        self.set_has_input(false);
        self.turn(-3.5, 5., false);
    }

    pub(in crate::ui) fn shake_blocked(&self) {
        self.turn(-1.35, 2.5, true);
    }

    pub(super) fn advance(&self, direction: f64) {
        if !self.clearing.get() {
            self.turn(direction, 1., false);
        }
    }

    fn turn(&self, amount: f64, duration_scale: f64, blocked: bool) {
        self.auth.set(AuthEffect::Idle);
        let now = Instant::now();
        let from = self.offset(now);
        let rest = self
            .step
            .get()
            .filter(|previous| blocked && previous.blocked)
            .map_or(from, |previous| previous.rest);
        self.step.set(Some(Step {
            from,
            rest,
            turn: amount * self.reaction_strength * TAU / f64::from(planetary_sizes().0),
            duration_scale: duration_scale * self.reaction_duration,
            blocked,
            started: now,
        }));
        self.scene_wakes.borrow_mut().retain(|wake| wake());
        self.dial_wakes.borrow_mut().retain(|wake| wake());
    }

    fn offset(&self, now: Instant) -> f64 {
        self.step.get().map_or(0., |step| {
            let elapsed = now.saturating_duration_since(step.started).as_secs_f64();
            let progress = (elapsed / step.duration()).min(1.);
            if step.blocked {
                let remaining = 1. - progress;
                let shake = (TAU * 2.5 * progress).sin() * remaining.powi(2);
                return step.rest + (step.from - step.rest) * remaining + step.turn * shake;
            }
            let eased = if progress < 1. {
                1. - (-8. * progress).exp() * (12. * progress).cos()
            } else {
                1.
            };
            step.from + step.turn * eased
        })
    }

    fn phase(&self, idle: bool) -> f64 {
        let now = Instant::now();
        self.offset(now) + if idle { self.elapsed() * 0.16 } else { 0. }
    }

    pub(super) fn wave_pulse(&self) -> f64 {
        self.step
            .get()
            .map_or(0., |step| step.turn.signum() * self.flash())
    }

    pub(super) fn flash(&self) -> f64 {
        self.step.get().map_or(0., |step| {
            self.reaction_strength
                * (1. - step.started.elapsed().as_secs_f64() * 3.8 / step.duration_scale).max(0.)
        })
    }
}

fn meshed_angle(parent_angle: f64, parent_teeth: u16, teeth: u16, bearing: f64) -> f64 {
    // tooth-count ratio and angular velocity correlation
    bearing + PI + (f64::from(parent_teeth) * (bearing - parent_angle) - PI) / f64::from(teeth)
}

pub(super) enum GearLayer<'a> {
    Cairo(&'a cairo::Context),
    Snapshot(&'a gtk::Snapshot, f64),
}

impl GearLayer<'_> {
    pub(super) fn transformed(&self, x: f64, y: f64, scale: f64, draw: impl FnOnce(Self)) {
        match *self {
            Self::Cairo(cr) => {
                let _ = cr.save();
                cr.translate(x, y);
                cr.scale(scale, scale);
                draw(Self::Cairo(cr));
                let _ = cr.restore();
            }
            Self::Snapshot(snapshot, density) => {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(x as f32, y as f32));
                snapshot.scale(scale as f32, scale as f32);
                draw(Self::Snapshot(snapshot, density * scale));
                snapshot.restore();
            }
        }
    }

    pub(super) fn cairo(&self, bounds: &graphene::Rect, draw: impl FnOnce(&cairo::Context)) {
        match *self {
            Self::Cairo(cr) => draw(cr),
            Self::Snapshot(snapshot, _) => draw(&snapshot.append_cairo(bounds)),
        }
    }
}

struct GearTexture {
    pixels: i32,
    color: Color,
    texture: gdk::MemoryTexture,
}

struct Gear {
    teeth: u16,
    pitch: f64,
    outline: cairo::Path,
    wire_detail: Option<cairo::Path>,
    texture: RefCell<Option<GearTexture>>,
}

impl Gear {
    fn new(teeth: u16, scale: f64, internal: bool) -> Self {
        let pitch = f64::from(teeth) * scale;
        let surface = cairo::RecordingSurface::create(cairo::Content::ColorAlpha, None)
            .expect("record gear outline");
        let cr = cairo::Context::new(&surface).expect("create gear path context");
        for tooth in 0..teeth {
            let sectors = [
                (-0.5, -1.16),
                (-0.30, -1.16),
                (-0.17, 0.91),
                (0.17, 0.91),
                (0.30, -1.16),
            ];
            for (position, depth) in sectors {
                let angle = (f64::from(tooth) + position) * TAU / f64::from(teeth);
                let radius = pitch + depth * scale * if internal { -1. } else { 1. };
                cr.line_to(radius * angle.cos(), radius * angle.sin());
            }
        }
        cr.close_path();
        let outline = cr.copy_path().expect("copy gear outline");
        let wire_detail = (!internal).then(|| {
            cr.new_path();
            cr.arc(0., 0., pitch * 0.27, 0., TAU);
            let spokes = if teeth >= 26 { 6 } else { 4 };
            for index in 0..spokes {
                let (s, c) = (TAU * f64::from(index) / f64::from(spokes)).sin_cos();
                cr.move_to(c * pitch * 0.27, s * pitch * 0.27);
                cr.line_to(c * pitch * 0.92, s * pitch * 0.92);
            }
            cr.copy_path().expect("copy gear wireframe")
        });
        Self {
            teeth,
            pitch,
            outline,
            wire_detail,
            texture: RefCell::default(),
        }
    }

    fn append(&self, target: &GearLayer<'_>, center: (f64, f64), angle: f64, paint: Paint) {
        if let GearLayer::Cairo(cr) = *target {
            self.draw(cr, center, angle, paint);
            return;
        }
        // Leave room for the tooth tips, stroke, and transparent texture border.
        let radius = self.pitch * (1. + 2. / f64::from(self.teeth)) + 3.;
        target.transformed(center.0, center.1, 1., |target| {
            let rect = graphene::Rect::new(
                -radius as f32,
                -radius as f32,
                (2. * radius) as f32,
                (2. * radius) as f32,
            );
            if let GearLayer::Snapshot(snapshot, density) = target
                && let Some(color) = paint.wire
                && self.append_wire_texture(snapshot, density, radius, angle, paint, color)
            {
                return;
            }
            target.cairo(&rect, |cr| self.draw(cr, (0., 0.), angle, paint));
        });
    }

    fn append_wire_texture(
        &self,
        snapshot: &gtk::Snapshot,
        density: f64,
        radius: f64,
        angle: f64,
        paint: Paint,
        color: Color,
    ) -> bool {
        // A little extra sampling keeps thin strokes sharp through rotation.
        // Round up to avoid rebuilding textures for each pixel of a resize.
        let pixels = ((2. * radius * density * 1.5 / 32.).ceil() as i32) * 32;
        if !(32..=2048).contains(&pixels) {
            return false;
        }
        let mut cache = self.texture.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|entry| entry.pixels != pixels || entry.color != color)
        {
            let Some(texture) = self.wire_texture(pixels, radius, paint) else {
                return false;
            };
            *cache = Some(GearTexture {
                pixels,
                color,
                texture,
            });
        }
        let Some(entry) = cache.as_ref() else {
            return false;
        };
        snapshot.save();
        snapshot.rotate(angle.rem_euclid(TAU).to_degrees() as f32);
        snapshot.push_opacity(paint.opacity);
        snapshot.append_texture(
            &entry.texture,
            &graphene::Rect::new(
                -radius as f32,
                -radius as f32,
                (2. * radius) as f32,
                (2. * radius) as f32,
            ),
        );
        snapshot.pop();
        snapshot.restore();
        true
    }

    fn wire_texture(
        &self,
        pixels: i32,
        radius: f64,
        mut paint: Paint,
    ) -> Option<gdk::MemoryTexture> {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, pixels, pixels).ok()?;
        let cr = cairo::Context::new(&surface).ok()?;
        let center = f64::from(pixels) / 2.;
        cr.translate(center, center);
        cr.scale(center / radius, center / radius);
        paint.opacity = 1.;
        self.draw(&cr, (0., 0.), 0., paint);
        drop(cr);
        let stride = surface.stride() as usize;
        let format = if cfg!(target_endian = "little") {
            gdk::MemoryFormat::B8g8r8a8Premultiplied
        } else {
            gdk::MemoryFormat::A8r8g8b8Premultiplied
        };
        let bytes = glib::Bytes::from_owned(surface.take_data().ok()?);
        Some(gdk::MemoryTexture::new(
            pixels, pixels, format, &bytes, stride,
        ))
    }

    fn draw(&self, cr: &cairo::Context, center: (f64, f64), angle: f64, paint: Paint) {
        let _ = cr.save();
        cr.translate(center.0, center.1);
        cr.rotate(angle);
        let radius = self.pitch;
        let Paint {
            face: (r, g, b),
            hub,
            opacity: strength,
            wire,
        } = paint;
        cr.append_path(&self.outline);
        if let Some((r, g, b)) = wire {
            if let Some(detail) = &self.wire_detail {
                cr.append_path(detail);
            }
            cr.set_source_rgba(r, g, b, strength);
            cr.set_line_width((radius * 0.013).clamp(0.75, 1.35));
            let _ = cr.stroke();
            let _ = cr.restore();
            return;
        }

        let disc = radius * 0.78;
        let material = cairo::LinearGradient::new(-radius, -radius, radius, radius);
        material.add_color_stop_rgba(0., r * 0.36, g * 0.36, b * 0.36, strength);
        material.add_color_stop_rgba(0.43, r, g, b, strength);
        material.add_color_stop_rgba(0.48, r * 0.74, g * 0.61, b * 0.55, strength);
        material.add_color_stop_rgba(1., r * 0.38, g * 0.36, b * 0.40, strength);

        cr.new_sub_path();
        cr.arc_negative(0., 0., disc, TAU, 0.);
        let _ = cr.set_source(&material);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(r, g, b, strength * 0.82);
        cr.set_line_width((radius * 0.018).clamp(0.7, 1.7));
        let _ = cr.stroke();

        cr.set_line_cap(cairo::LineCap::Round);
        let spokes = if self.teeth >= 26 { 6 } else { 4 };
        for index in 0..spokes {
            let a = TAU * f64::from(index) / f64::from(spokes);
            let (s, c) = a.sin_cos();
            cr.move_to(c * radius * 0.30, s * radius * 0.30);
            cr.line_to(c * disc, s * disc);
        }
        cr.set_source_rgba(r * 0.58, g * 0.50, b * 0.53, strength);
        cr.set_line_width(radius * 0.114);
        let _ = cr.stroke();
        cr.arc(0., 0., disc * 0.98, 0., TAU);
        cr.set_source_rgba(r, g, b, strength * 0.48);
        cr.set_line_width(0.7);
        let _ = cr.stroke();

        cr.arc(0., 0., radius * 0.30, 0., TAU);
        cr.set_source_rgba(0.025, 0.071, 0.099, strength);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(hub.0, hub.1, hub.2, strength * 0.72);
        cr.set_line_width((radius * 0.03).clamp(0.75, 2.0));
        let _ = cr.stroke();
        cr.arc(0., 0., radius * 0.105, 0., TAU);
        cr.set_source_rgba(r, g, b, strength * 0.78);
        let _ = cr.fill();
        let _ = cr.restore();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    parent: usize,
    bearing: f64,
    teeth: u16,
    pitch: f64,
    x: f64,
    y: f64,
    tone: f64,
}

fn placements(
    random: &mut Random,
    x: f64,
    y: f64,
    teeth: u16,
    pitch: f64,
    chain: &[(usize, u16, f64)],
) -> Vec<Placement> {
    let bounds = if x < 570. { (5., 475.) } else { (665., 1135.) };
    let scale = pitch * random.between(0.86, 1.08);
    let teeth = (f64::from(teeth) * random.between(0.87, 1.10)).round() as u16;
    let mut gears = vec![Placement {
        parent: 0,
        bearing: 0.,
        teeth,
        pitch: f64::from(teeth) * scale,
        x: x + random.between(-12., 12.),
        y: y + random.between(-10., 10.),
        tone: random.between(0., 0.26),
    }];
    // A template gear can be omitted. Keep its index so its children can be
    // skipped too, and resolve accepted gears to their actual axles.
    let mut placed = vec![Some(0)];
    for (index, &(parent, teeth, bearing)) in chain.iter().enumerate() {
        let parent = placed[parent];
        placed.push(None);
        let Some(parent) = parent else { continue };
        let is_leaf = !chain.iter().any(|&(p, _, _)| p == index + 1);
        if is_leaf && random.between(0., 1.) < 0.18 {
            continue;
        }

        let axle = gears[parent];
        for _ in 0..12 {
            let teeth = (f64::from(teeth) * random.between(0.74, 1.19)).round() as u16;
            let bearing = bearing + random.between(-0.25, 0.25);
            let pitch = f64::from(teeth) * scale;
            let distance = axle.pitch + pitch;
            let x = axle.x + bearing.cos() * distance;
            let y = axle.y + bearing.sin() * distance;
            let edge = pitch + scale;
            let fits = x - edge >= bounds.0
                && x + edge <= bounds.1
                && y - edge >= 7.
                && y + edge <= 333.
                && gears.iter().enumerate().all(|(i, other)| {
                    i == parent
                        || (x - other.x).hypot(y - other.y) >= pitch + other.pitch + 2. * scale
                });
            if !fits {
                continue;
            }

            let tone = if random.between(0., 1.) < 0.40 {
                random.between(0.72, 1.)
            } else {
                random.between(0., 0.38)
            };
            placed[index + 1] = Some(gears.len());
            gears.push(Placement {
                parent,
                bearing,
                teeth,
                pitch,
                x,
                y,
                tone,
            });
            break;
        }
    }
    gears
}

struct Link {
    shape: Gear,
    phase_factor: f64,
    phase_offset: f64,
    center: (f64, f64),
    tone: f64,
}

struct Train {
    links: Vec<Link>,
}

impl Train {
    fn new(x: f64, y: f64, teeth: u16, pitch: f64, chain: &[(usize, u16, f64)]) -> Self {
        let mut random = Random::new(("foreground gear train", x.to_bits()));
        let mut links: Vec<Link> = Vec::new();
        for (index, position) in placements(&mut random, x, y, teeth, pitch, chain)
            .into_iter()
            .enumerate()
        {
            let (phase_factor, phase_offset) = if index == 0 {
                (1., 0.)
            } else {
                let parent = &links[position.parent];
                (
                    -parent.phase_factor * f64::from(parent.shape.teeth)
                        / f64::from(position.teeth),
                    meshed_angle(
                        parent.phase_offset,
                        parent.shape.teeth,
                        position.teeth,
                        position.bearing,
                    ),
                )
            };
            links.push(Link {
                shape: Gear::new(
                    position.teeth,
                    position.pitch / f64::from(position.teeth),
                    false,
                ),
                phase_factor,
                phase_offset,
                center: (position.x, position.y),
                tone: position.tone,
            });
        }
        Self { links }
    }

    fn draw(&self, target: &GearLayer, root: f64, strength: f64, depth: bool, metal: GearStyle) {
        for link in &self.links {
            let angle = root * link.phase_factor + link.phase_offset;
            let tone = if depth { 1. - link.tone } else { link.tone };
            let color = mix_color(metal.warm, metal.cool, tone);
            link.shape.append(
                target,
                link.center,
                angle,
                metal.paint(color, metal.cool, strength),
            );
        }
    }
}

fn halo(cr: &cairo::Context, x: f64, y: f64, radius: f64, color: Color, opacity: f64) {
    let gradient = cairo::RadialGradient::new(x, y, 0., x, y, radius);
    gradient.add_color_stop_rgba(0., color.0, color.1, color.2, opacity);
    gradient.add_color_stop_rgba(0.52, color.0, color.1, color.2, opacity * 0.35);
    gradient.add_color_stop_rgba(1., color.0, color.1, color.2, 0.);
    cr.arc(x, y, radius, 0., TAU);
    let _ = cr.set_source(&gradient);
    let _ = cr.fill();
}

pub(super) struct BackgroundGears {
    pairs: [[Gear; 2]; 2],
    metal: GearStyle,
    tone: [f64; 2],
}

impl BackgroundGears {
    pub(super) fn new(config: &crate::config::Clockwork) -> Self {
        let mut random = Random::new("background gears");
        let left = random.between(2.85, 3.25);
        let right = random.between(2.65, 3.05);
        Self {
            pairs: [
                [Gear::new(78, left, false), Gear::new(36, left, false)],
                [Gear::new(67, right, false), Gear::new(44, right, false)],
            ],
            metal: config.into(),
            tone: [random.between(0.10, 0.35), random.between(0.72, 0.95)],
        }
    }

    pub(super) fn draw(&self, target: &GearLayer, width: f64, height: f64, drive: &Drive) {
        let phase = drive.phase(self.metal.idle);
        let flash = drive.flash();
        let scale = (width / 1280.).min(height / 720.);
        if scale <= 0. {
            return;
        }

        // Let the big wheels run off the edges while keeping the clock clear.
        let anchors = [
            (width * 0.028, height * 0.34),
            (width * 0.985, height * 0.53),
        ];
        for (index, ((x, y), [root, idler])) in anchors.into_iter().zip(&self.pairs).enumerate() {
            let (bearing, speed) = if index == 0 {
                (-0.42_f64, 0.58)
            } else {
                (-2.03_f64, -0.66)
            };
            let (sin, cos) = bearing.sin_cos();
            let distance = root.pitch + idler.pitch;
            let turn = phase * speed;
            let face = mix_color(self.metal.warm, self.metal.cool, self.tone[index]);
            let opposing = mix_color(self.metal.warm, self.metal.cool, 1. - self.tone[index]);

            target.transformed(x, y, scale, |target| {
                root.append(
                    &target,
                    (0., 0.),
                    turn,
                    self.metal.paint(face, opposing, 0.22 + 0.22 * flash),
                );
                idler.append(
                    &target,
                    (cos * distance, sin * distance),
                    meshed_angle(turn, root.teeth, idler.teeth, bearing),
                    self.metal.paint(opposing, face, 0.18 + 0.18 * flash),
                );
            });
        }
    }
}

pub(super) struct GearTrains {
    rear: Option<[Train; 2]>,
    front: [Train; 2],
    metal: GearStyle,
}

impl GearTrains {
    pub(super) fn new(config: &crate::config::Clockwork) -> Self {
        Self {
            metal: config.into(),
            rear: config.elements.rear_cogs.then(|| {
                [
                    Train::new(
                        222.,
                        155.,
                        64,
                        1.40,
                        &[(0, 29, -0.65), (1, 21, 0.70), (0, 25, 1.97)],
                    ),
                    Train::new(
                        903.,
                        143.,
                        63,
                        1.48,
                        &[(0, 26, -2.35), (1, 23, 2.88), (0, 19, 0.98)],
                    ),
                ]
            }),
            front: [
                Train::new(
                    137.,
                    201.,
                    48,
                    1.40,
                    &[
                        (0, 22, -0.75),
                        (1, 30, 0.05),
                        (2, 17, -0.93),
                        (2, 24, 0.91),
                        (0, 17, 0.71),
                        (5, 23, -0.16),
                    ],
                ),
                Train::new(
                    990.,
                    174.,
                    50,
                    1.48,
                    &[
                        (0, 23, 2.69),
                        (1, 39, 3.73),
                        (2, 16, 2.29),
                        (2, 24, 4.38),
                        (0, 20, -1.85),
                        (5, 24, -2.78),
                    ],
                ),
            ],
        }
    }

    pub(super) fn draw(&self, target: &GearLayer, w: f64, h: f64, drive: &Drive, rear: bool) {
        let scale = (w / 1140.).min(h / 340.);
        if scale <= 0. {
            return;
        }
        target.transformed(
            (w - 1140. * scale) / 2.,
            (h - 340. * scale) / 2.,
            scale,
            |target| {
                let angle = drive.phase(self.metal.idle);
                if rear {
                    if self.metal.wire.is_none() {
                        target.cairo(&graphene::Rect::new(0., 0., 1140., 354.), |cr| {
                            self.draw_rear_details(cr, angle);
                        });
                    }
                    if let Some([left, right]) = &self.rear {
                        left.draw(&target, -angle * 0.55, 0.30, true, self.metal);
                        right.draw(&target, angle * 0.56, 0.30, true, self.metal);
                    }
                } else {
                    self.front[0].draw(&target, angle * 0.74, 0.91, false, self.metal);
                    self.front[1].draw(&target, -angle * 0.71, 0.93, false, self.metal);
                }
            },
        );
    }

    fn draw_rear_details(&self, cr: &cairo::Context, angle: f64) {
        let GearStyle {
            warm, cool, glow, ..
        } = self.metal;
        if glow {
            for (x, y, tint) in [
                (195., 176., warm),
                (324., 203., cool),
                (841., 154., cool),
                (991., 186., warm),
            ] {
                halo(cr, x, y, 148., tint, 0.24);
            }
        }
        for (x, y, radius) in [
            (191., 182., 116.),
            (293., 195., 105.),
            (877., 145., 120.),
            (952., 173., 126.),
        ] {
            cr.arc(x, y, radius, 0., TAU);
            cr.set_line_width(1.);
            cr.set_source_rgba(cool.0, cool.1, cool.2, 0.32);
            let _ = cr.stroke();
            cr.arc(x, y, radius - 5., angle * 0.7, angle * 0.7 + 0.72);
            cr.set_line_width(2.);
            cr.set_source_rgba(warm.0, warm.1, warm.2, 0.65);
            let _ = cr.stroke();
        }
    }
}

pub(super) struct UnlockDial {
    sun: Gear,
    planet: Gear,
    ring: Gear,
    metal: GearStyle,
}

impl UnlockDial {
    pub(super) fn new(config: &crate::config::Clockwork) -> Self {
        let (sun, planet) = planetary_sizes();
        let ring = sun + 2 * planet;
        let pitch = 65.1 / f64::from(ring);
        let mut random = Random::new("unlock dial");
        let mut metal = GearStyle::from(config);
        let (warm, cool) = (metal.warm, metal.cool);
        metal.warm = mix_color(warm, cool, random.between(0., 0.26));
        metal.cool = mix_color(warm, cool, random.between(0.76, 1.));
        Self {
            metal,
            sun: Gear::new(sun, pitch, false),
            planet: Gear::new(planet, pitch, false),
            ring: Gear::new(ring, pitch, true),
        }
    }

    pub(super) fn draw(&self, cr: &cairo::Context, center: (f64, f64), drive: &Drive) {
        let _ = cr.save();
        cr.translate(center.0, center.1);
        let GearStyle {
            warm,
            cool,
            denied: error,
            glow,
            wire,
            ..
        } = self.metal;
        let auth = drive.auth.get();
        let busy = auth == AuthEffect::Checking;
        let accent = if auth == AuthEffect::Denied {
            error
        } else {
            cool
        };
        let flash = drive.flash();
        let phase = drive.phase(self.metal.idle);
        if glow {
            halo(cr, 0., 0., 91., accent, 0.44 + flash * 0.28);
        }
        if wire.is_none() {
            cr.arc(0., 0., 73., 0., TAU);
            cr.set_source_rgba(0.025, 0.044, 0.071, 0.96);
            let _ = cr.fill();
        }

        let sun = self.sun.teeth;
        let planet = self.planet.teeth;
        let planet_rotation = meshed_angle(phase, sun, planet, 0.);
        let ring_rotation = (f64::from(planet) * planet_rotation - PI) / f64::from(self.ring.teeth);
        let _ = cr.save();
        cr.rotate(ring_rotation);
        cr.arc(0., 0., 73., 0., TAU);
        cr.append_path(&self.ring.outline);
        if let Some((r, g, b)) = self.metal.wire_ink(warm) {
            cr.set_source_rgba(r, g, b, 0.92);
            cr.set_line_width(1.05);
            let _ = cr.stroke();
        } else {
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            let bronze = cairo::LinearGradient::new(-60., -45., 63., 51.);
            for (stop, shade, light) in [
                (0., 0.44, 0.),
                (0.39, 0.77, 0.23),
                (0.50, 0.79, 0.),
                (1., 0.35, 0.),
            ] {
                bronze.add_color_stop_rgb(
                    stop,
                    warm.0 * shade + light,
                    warm.1 * shade + light,
                    warm.2 * shade + light,
                );
            }
            let _ = cr.set_source(&bronze);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(warm.0, warm.1, warm.2, 0.92);
            cr.set_line_width(1.25);
            let _ = cr.stroke();
        }
        let _ = cr.restore();

        if drive.has_input.get() {
            self.sun
                .draw(cr, (0., 0.), phase, self.metal.paint(accent, accent, 1.));
        }
        for index in 0..3 {
            let bearing = f64::from(index) * TAU / 3.;
            let distance = self.sun.pitch + self.planet.pitch;
            let x = distance * bearing.cos();
            let y = distance * bearing.sin();
            self.planet.draw(
                cr,
                (x, y),
                meshed_angle(phase, sun, planet, bearing),
                self.metal.paint(warm, accent, 0.98),
            );
        }

        if wire.is_some() {
            if auth != AuthEffect::Idle {
                let color = self.metal.wire_ink(accent).unwrap_or(accent);
                let angle = drive.elapsed() * if busy { 5. } else { 0. };
                cr.set_source_rgba(color.0, color.1, color.2, 0.85);
                cr.set_line_width(1.1);
                cr.arc(0., 0., 79., angle, angle + if busy { 1.8 } else { TAU });
                let _ = cr.stroke();
            }
            let _ = cr.restore();
            return;
        }

        cr.set_source_rgba(accent.0, accent.1, accent.2, 0.35 + flash * 0.35);
        cr.set_line_width(1.);
        cr.arc(0., 0., 79., 0., TAU);
        let _ = cr.stroke();
        for i in 0..48 {
            let angle = f64::from(i) * TAU / 48.;
            let (s, c) = angle.sin_cos();
            let start = if i % 4 == 0 { 80. } else { 82. };
            cr.move_to(start * c, start * s);
            cr.line_to(85. * c, 85. * s);
        }
        let _ = cr.stroke();

        for offset in [0., PI] {
            let angle = offset
                + if busy {
                    drive.elapsed() * 5.0
                } else {
                    phase + 0.4
                };
            cr.arc(0., 0., 87., angle, angle + if busy { 1.50 } else { 0.56 });
            cr.set_line_width(1.7 + flash);
            cr.set_source_rgba(accent.0, accent.1, accent.2, 0.85);
            let _ = cr.stroke();
        }
        let _ = cr.restore();
    }
}
