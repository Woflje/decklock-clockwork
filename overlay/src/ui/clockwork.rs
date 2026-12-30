use gtk::{cairo, glib, graphene, prelude::*};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::{Rc, Weak};

mod clock_glow;
mod gears;
mod scene;
pub(super) mod sway;
pub(super) use clock_glow::clock_box;
pub(super) use gears::Drive;
use gears::GearLayer;

use crate::config::{Clockwork, ClockworkColors, ClockworkRenderBackend, CogStyle, SceneLayer};

thread_local! {
    static SESSION_DRIVE: RefCell<Weak<Drive>> = const { RefCell::new(Weak::new()) };
}

pub(super) fn input_drive(config: &Clockwork, preview: bool) -> Rc<Drive> {
    if preview {
        return Rc::new(Drive::new(config));
    }
    SESSION_DRIVE.with_borrow_mut(|current| {
        current.upgrade().unwrap_or_else(|| {
            let drive = Rc::new(Drive::new(config));
            *current = Rc::downgrade(&drive);
            drive
        })
    })
}

fn animate_area(
    area: &gtk::DrawingArea,
    max_fps: u32,
    drive: &Rc<Drive>,
    idle_motion: bool,
    dial: bool,
) {
    area.set_can_target(false);
    let weak_area = area.downgrade();
    let weak_drive = Rc::downgrade(drive);
    let ticking = Rc::new(Cell::new(false));
    let wake = move || {
        let (Some(area), Some(drive)) = (weak_area.upgrade(), weak_drive.upgrade()) else {
            return false;
        };
        if !ticking.replace(true) {
            let ticking = ticking.clone();
            let next = Cell::new(0);
            let previous = Cell::new(0);
            area.add_tick_callback(move |area, clock| {
                let now = clock.frame_time();
                let tick = now - previous.replace(now);
                if let Some(deadline) = crate::animation::due(now, next.get(), tick, max_fps) {
                    next.set(deadline);
                    area.queue_draw();
                    // Draw the final settled frame before releasing the frame clock.
                    if !idle_motion && !drive.is_moving(dial) {
                        ticking.set(false);
                        return glib::ControlFlow::Break;
                    }
                }
                glib::ControlFlow::Continue
            });
        }
        true
    };
    if idle_motion || drive.is_moving(dial) {
        wake();
    }
    drive.on_change(dial, wake);
}

struct Sample {
    x: f64,
    crest: (f64, f64),
    reflection: (f64, f64),
    amplitude: f64,
}

impl Sample {
    fn at(x: f64) -> Self {
        Self {
            x,
            crest: (12.6 * x + 3.8 * x * x).sin_cos(),
            reflection: (21.7 * x - 5.3 * x * x).sin_cos(),
            amplitude: (PI * x).sin().powf(1.2),
        }
    }

    fn height(&self, level: f64, crest: (f64, f64), reflection: (f64, f64)) -> f64 {
        let first = self.crest.0 * crest.1 + self.crest.1 * crest.0;
        let second = self.reflection.0 * reflection.1 + self.reflection.1 * reflection.0;
        0.5 + level * (0.26 + 0.065 * self.x) + self.amplitude * (0.205 * first + 0.065 * second)
    }
}

fn wave_y(sample: f64, height: f64) -> f64 {
    const MIN: f64 = 0.5 - (0.325 + 0.27);
    const MAX: f64 = 0.5 + (0.325 + 0.27);
    let margin = 5_f64.min(height / 2.);
    margin + (sample - MIN) * (height - 2. * margin) / (MAX - MIN)
}

fn waves(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    phase: f64,
    samples: &[Sample],
    colors: ClockworkColors,
) {
    let gradients = [
        (colors.wave_low.rgb(), 0.48),
        (colors.wave_mid.rgb(), 0.57),
        (colors.wave_high.rgb(), 0.88),
    ]
    .map(|((r, g, b), alpha)| {
        let gradient = cairo::LinearGradient::new(0., 0., w, 0.);
        for (stop, alpha) in [(0., 0.), (0.14, alpha), (0.86, alpha), (1., 0.)] {
            gradient.add_color_stop_rgba(stop, r, g, b, alpha);
        }
        gradient
    });
    for line in 0..36 {
        let level = 2. * line as f64 / 35. - 1.;
        let crest = (phase + 1.85 * level).sin_cos();
        let reflection = (-1.35 * phase - 3.7 * level).sin_cos();
        let accented = line % 7 == 0;
        let _ = cr.set_source(&gradients[if accented { 2 } else { line % 2 }]);
        cr.set_line_width(if accented { 1.1 } else { 0.75 });
        cr.move_to(0., wave_y(0.5 + level * 0.26, h));
        for sample in samples {
            cr.line_to(
                sample.x * w,
                wave_y(sample.height(level, crest, reflection), h),
            );
        }
        let _ = cr.stroke();
    }
}

pub(super) fn backdrop(config: &Clockwork, drive: Rc<Drive>, animate: bool) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.set_can_target(false);
    let base = gtk::DrawingArea::new();
    let wallpaper = config.wallpaper.as_ref().and_then(|path| {
        match gtk::gdk::Texture::from_file(&gtk::gio::File::for_path(path)) {
            Ok(texture) => Some(texture),
            Err(error) => {
                eprintln!(
                    "Clockwork wallpaper unavailable ({}): {error}",
                    path.display()
                );
                None
            }
        }
    });
    let colors = config.colors;
    let tint = if wallpaper.is_some() {
        1. - config.wallpaper_opacity
    } else {
        1.
    };
    base.set_draw_func(move |_, cr, _, h| {
        let gradient = cairo::LinearGradient::new(0., 0., 0., f64::from(h));
        for (stop, color) in [(0., colors.background_top), (1., colors.background_bottom)] {
            let (r, g, b) = color.rgb();
            gradient.add_color_stop_rgba(stop, r, g, b, tint);
        }
        let _ = cr.set_source(&gradient);
        let _ = cr.paint();
    });
    if let Some(texture) = wallpaper {
        let picture = gtk::Picture::for_paintable(&texture);
        picture.set_widget_name("clockwork-wallpaper");
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk::ContentFit::Cover);
        overlay.set_child(Some(&picture));
        overlay.add_overlay(&base);
    } else {
        overlay.set_child(Some(&base));
    }

    if !animate {
        return overlay;
    }

    let background = config
        .elements
        .background_cogs
        .then(|| gears::BackgroundGears::new(config));
    let samples = config.waves().then(|| {
        (0..=100)
            .map(|sample| Sample::at(f64::from(sample) / 100.))
            .collect::<Vec<_>>()
    });
    let trains = config.cogs().then(|| gears::GearTrains::new(config));
    if background.is_none() && samples.is_none() && trains.is_none() {
        return overlay;
    }

    let idle_motion = (config.gears_idle && (background.is_some() || trains.is_some()))
        || (config.waves_idle && samples.is_some());
    let scene: scene::Scene = glib::Object::new();
    animate_area(
        scene.upcast_ref(),
        config.max_fps,
        &drive,
        idle_motion,
        false,
    );
    scene.set_widget_name("clockwork-scene");
    if background.is_none() {
        scene.set_hexpand(true);
        scene.set_valign(gtk::Align::End);
        scene.set_size_request(-1, 372);
    }
    let order = config.layer_order;
    let render_scale = match config.render_backend {
        ClockworkRenderBackend::Auto => 1.,
        ClockworkRenderBackend::Hybrid | ClockworkRenderBackend::Cpu => config.render_scale,
    };
    let waves_idle = config.waves_idle;
    let paint = move |target: &GearLayer, w: f64, h: f64| {
        let phase = 0.55
            + drive.wave_pulse() * 0.35
            + if waves_idle {
                drive.elapsed() * 1.25
            } else {
                0.
            };
        let band = h.min(340.);
        for layer in order {
            match layer {
                SceneLayer::BackgroundCogs => {
                    if let Some(background) = &background {
                        background.draw(target, w, h, &drive);
                    }
                }
                SceneLayer::Waves => {
                    if let Some(samples) = &samples {
                        target.transformed(0., h - band, 1., |target| {
                            target.cairo(
                                &graphene::Rect::new(0., 0., w as f32, band as f32),
                                |cr| {
                                    waves(cr, w, band, phase, samples, colors);
                                },
                            );
                        });
                    }
                }
                SceneLayer::RearCogs | SceneLayer::Cogs => {
                    if let Some(trains) = &trains {
                        target.transformed(0., h - band, 1., |target| {
                            trains.draw(&target, w, band, &drive, layer == SceneLayer::RearCogs);
                        });
                    }
                }
            }
        }
    };

    let paint = Rc::new(paint);
    if render_scale == 1.
        && config.render_backend == ClockworkRenderBackend::Hybrid
        && config.cog_style == CogStyle::Wireframe
    {
        let paint = paint.clone();
        scene.set_paint(move |snapshot, w, h, density| {
            paint(&GearLayer::Snapshot(snapshot, density), w, h);
        });
    }
    scene.set_draw_func(move |_, cr, w, h| {
        if w <= 0 || h <= 0 {
            return;
        }
        let (w, h) = (f64::from(w), f64::from(h));
        let scale = if render_scale < 1. {
            render_scale.min(1440. / w.max(h))
        } else {
            1.
        };
        if scale < 1.
            && let Ok(surface) = cairo::ImageSurface::create(
                cairo::Format::ARgb32,
                (w * scale).ceil() as i32,
                (h * scale).ceil() as i32,
            )
            && let Ok(raster) = cairo::Context::new(&surface)
        {
            raster.scale(scale, scale);
            paint(&GearLayer::Cairo(&raster), w, h);
            drop(raster);
            let _ = cr.save();
            cr.scale(scale.recip(), scale.recip());
            if cr.set_source_surface(&surface, 0., 0.).is_ok() {
                cr.source().set_filter(cairo::Filter::Bilinear);
                let _ = cr.paint();
            }
            let _ = cr.restore();
        } else {
            paint(&GearLayer::Cairo(cr), w, h);
        }
    });
    overlay.add_overlay(&scene);
    overlay
}

pub(super) fn ring(
    config: &Clockwork,
    entry: &gtk::Entry,
    drive: Rc<Drive>,
    animate: bool,
) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    entry.set_opacity(0.);
    entry.set_can_target(false);
    entry.set_width_chars(1);
    entry.set_max_width_chars(1);
    overlay.add_overlay(entry);
    let input_drive = drive.clone();
    let previous_length = Cell::new(entry.text().chars().count());
    entry.connect_changed(move |entry| {
        let length = entry.text().chars().count();
        let previous = previous_length.replace(length);
        input_drive.set_has_input(length != 0);
        if entry.is_sensitive() {
            match length.cmp(&previous) {
                std::cmp::Ordering::Less => input_drive.advance(-1.),
                std::cmp::Ordering::Greater => input_drive.advance(1.),
                std::cmp::Ordering::Equal => {}
            }
        }
    });
    let focus = gtk::EventControllerFocus::new();
    let focused_entry = entry.downgrade();
    let focus_drive = drive.clone();
    focus.connect_enter(move |_| {
        if let Some(entry) = focused_entry.upgrade() {
            focus_drive.set_has_input(!entry.text().is_empty());
        }
    });
    entry.add_controller(focus);
    if !animate || !config.elements.dial {
        overlay.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
        return overlay;
    }
    let dial = gtk::DrawingArea::new();
    animate_area(&dial, config.max_fps, &drive, config.gears_idle, true);
    dial.set_widget_name("clockwork-ring");
    dial.set_content_width(188);
    dial.set_content_height(188);
    let gears = gears::UnlockDial::new(config);
    dial.set_draw_func(move |_, cr, w, h| {
        gears.draw(cr, (f64::from(w) / 2., f64::from(h) / 2.), &drive);
    });

    overlay.set_child(Some(&dial));
    overlay
}
