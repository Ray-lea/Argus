//! Observe contact phases without claiming the gesture they may produce.
use super::{App, EntityId, TouchEvent, Window};
use std::ops::Range;

type Observe = Box<dyn Fn(&TouchEvent, &Window, &App) -> bool>;

pub(super) struct TouchObserver {
    view: EntityId,
    observe: Observe,
}

impl Window {
    /// Observe touch contacts before tap, long press and pan recognition.
    /// Register during paint. The observer stays in the frame when its view
    /// is replayed. Returning true invalidates that view. Observers receive
    /// every phase, including when a contact moves outside their hitboxes.
    pub fn observe_touch_contacts(
        &mut self,
        observe: impl Fn(&TouchEvent, &Window, &App) -> bool + 'static,
    ) {
        self.invalidator.debug_assert_paint();
        let view = self.current_view();
        self.next_frame.touch_observers.push(Some(TouchObserver {
            view,
            observe: Box::new(observe),
        }));
    }

    pub(super) fn dispatch_touch_observers(&self, event: &TouchEvent, cx: &mut App) {
        for observer in self.rendered_frame.touch_observers.iter().flatten() {
            if (observer.observe)(event, self, cx) {
                cx.notify(observer.view);
            }
        }
    }

    pub(super) fn reuse_touch_observers(&mut self, range: Range<usize>) {
        self.next_frame.touch_observers.extend(
            self.rendered_frame.touch_observers[range]
                .iter_mut()
                .map(Option::take),
        );
    }
}
