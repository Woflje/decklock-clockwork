use gtk::{glib, prelude::*, subclass::prelude::*};
use std::cell::OnceCell;

type Paint = Box<dyn Fn(&gtk::Snapshot, f64, f64, f64)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Scene {
        pub(super) paint: OnceCell<Paint>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Scene {
        const NAME: &'static str = "ClockworkScene";
        type Type = super::Scene;
        type ParentType = gtk::DrawingArea;
    }

    impl ObjectImpl for Scene {}
    impl DrawingAreaImpl for Scene {}

    impl WidgetImpl for Scene {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(paint) = self.paint.get() else {
                self.parent_snapshot(snapshot);
                return;
            };
            let widget = self.obj();
            let native = widget.native();
            let renderer = native.as_ref().and_then(NativeExt::renderer);
            if renderer.is_none_or(|renderer| renderer.is::<gtk::gsk::CairoRenderer>()) {
                self.parent_snapshot(snapshot);
                return;
            }

            let width = widget.width();
            let height = widget.height();
            if width <= 0 || height <= 0 {
                return;
            }
            let density = native.and_then(|native| native.surface()).map_or_else(
                || f64::from(widget.scale_factor()),
                |surface| surface.scale(),
            );
            snapshot.push_clip(&gtk::graphene::Rect::new(
                0.,
                0.,
                width as f32,
                height as f32,
            ));
            paint(snapshot, f64::from(width), f64::from(height), density);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct Scene(ObjectSubclass<imp::Scene>)
        @extends gtk::DrawingArea, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Scene {
    pub(super) fn set_paint(&self, paint: impl Fn(&gtk::Snapshot, f64, f64, f64) + 'static) {
        let _ = self.imp().paint.set(Box::new(paint));
    }
}
