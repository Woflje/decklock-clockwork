use gtk::{gdk, glib, gsk, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ClockGlow;

    #[glib::object_subclass]
    impl ObjectSubclass for ClockGlow {
        const NAME: &'static str = "ClockworkClockGlow";
        type Type = super::ClockGlow;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for ClockGlow {}
    impl BoxImpl for ClockGlow {}

    impl WidgetImpl for ClockGlow {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            snapshot.push_shadow(&[gsk::Shadow::new(
                gdk::RGBA::new(0.78, 0.86, 1., 0.55),
                0.,
                0.,
                13.,
            )]);
            self.parent_snapshot(snapshot);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct ClockGlow(ObjectSubclass<imp::ClockGlow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

pub(in crate::ui) fn clock_box() -> gtk::Box {
    let widget: ClockGlow = glib::Object::builder()
        .property("orientation", gtk::Orientation::Vertical)
        .build();
    widget.set_overflow(gtk::Overflow::Visible);
    widget.upcast()
}
