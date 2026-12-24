//! The room a step leaves for its graphic, which the stage draws there: a
//! widget with nothing in it, as tall as the graphic where the page has the
//! height and shorter, down to its least, where it has not (the Mac's
//! `.frame(minHeight:maxHeight:)` on `ToolsRing`).

use std::cell::Cell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Room {
        /// The least and the full height.
        pub(super) heights: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Room {
        const NAME: &'static str = "TcFirstRunRoom";
        type Type = super::Room;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Room {}

    impl WidgetImpl for Room {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (least, full) = match orientation {
                gtk::Orientation::Vertical => self.heights.get(),
                _ => (0, 0),
            };
            (least, full, -1, -1)
        }
    }
}

glib::wrapper! {
    pub struct Room(ObjectSubclass<imp::Room>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Room {
    pub fn new(least: i32, full: i32) -> Self {
        let room: Self = glib::Object::new();
        room.set_can_target(false);
        room.set_heights(least, full);
        room
    }

    pub fn set_heights(&self, least: i32, full: i32) {
        if self.imp().heights.replace((least, full)) != (least, full) {
            self.queue_resize();
        }
    }
}
