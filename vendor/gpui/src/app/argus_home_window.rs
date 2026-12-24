//! Argus patch: an entity can stay with one window, whichever windows draw it.
//! `App::with_window`, and with it `WeakEntity::update_in`, goes to the
//! window that drew the entity last. A second window that shows the state of
//! the main one would take the main one's tasks over, and end them as it
//! closes.
use super::App;
use crate::{EntityId, WindowId};

impl App {
    /// Has `entity` updated in `window` from now on, for as long as both
    /// exist.
    pub fn keep_in_window(&mut self, entity: EntityId, window: WindowId) {
        self.home_window_by_entity.insert(entity, window);
    }

    /// The window `entity` is updated in: the one it is kept in, or else the
    /// one that drew it last.
    pub(super) fn window_of(&self, entity: EntityId) -> Option<WindowId> {
        let home = self.home_window_by_entity.get(&entity);
        home.or_else(|| self.current_window_by_entity.get(&entity))
            .copied()
    }
}
