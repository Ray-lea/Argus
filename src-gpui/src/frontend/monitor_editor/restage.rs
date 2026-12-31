//! The desktop's monitor on the stage while it is arranged anew: laid out,
//! it says where its groups and values are, and what is then elsewhere than
//! it was drawn glides there (`glide`). That is known only once all of it is
//! laid out: the first time it is laid out again right away, with everything
//! drawn where it was, so that nothing shows at its new place for a frame.
use super::glide::{Glides, plain};
use super::stage::{Spots, same_spots};
use super::*;
use crate::frontend::monitors::{Staging, desk_group_key, desk_value_key};
use crate::settings::{DesktopMonitor, desk_name_of};

/// The groups of the monitor and their values, by what they glide under.
#[derive(Clone, Default)]
pub(super) struct Pieces {
    /// Each value and the group that has it.
    values: Vec<(String, String)>,
    groups: Vec<String>,
}

impl Pieces {
    pub fn of(shelves: &[arrange::Shelf]) -> Self {
        let mut pieces = Self::default();
        for shelf in shelves {
            let Some(first) = shelf.items.first() else {
                continue;
            };
            let group = desk_group_key(&first.saved.text());
            let values = shelf.items.iter();
            let values = values.map(|item| desk_value_key(&desk_name_of(&item.reading, 0)));
            pieces
                .values
                .extend(values.map(|value| (value, group.clone())));
            pieces.groups.push(group);
        }
        pieces
    }

    /// How far from its place each is drawn: all the way, and inside of what
    /// holds it.
    fn away(&self, glides: &Glides, now: Instant) -> [HashMap<String, Point<f32>>; 2] {
        let still = |by: &Point<f32>| *by == Point::default();
        let (mut whole, mut own) = (HashMap::new(), HashMap::new());
        for group in &self.groups {
            let by = glides.offset(group, now);
            if !still(&by) {
                whole.insert(group.clone(), by);
                own.insert(group.clone(), by);
            }
        }
        for (value, group) in &self.values {
            let by = glides.offset(value, now);
            let inside = by - whole.get(group).copied().unwrap_or_default();
            if !still(&by) {
                whole.insert(value.clone(), by);
            }
            if !still(&inside) {
                own.insert(value.clone(), inside);
            }
        }
        [whole, own]
    }
}

type Again = Box<dyn FnOnce(HashMap<String, Point<f32>>, &mut Window, &mut App) -> AnyElement>;

type Changed = Box<dyn Fn(&mut Window, &mut App)>;

/// The monitor on the stage: `first` as it stands, and `again`, which draws
/// it with everything as far from its place as it is told.
pub(super) struct Restaged {
    pub first: AnyElement,
    pub again: Option<Again>,
    pub second: Option<AnyElement>,
    pub pieces: Pieces,
    pub glides: Rc<Glides>,
    /// How far from their places the parts are drawn in `first`.
    pub whole: HashMap<String, Point<f32>>,
    pub spots: monitors::Spots,
    pub values: monitors::Spots,
    /// What the editor keeps of both, from the monitor's top left corner,
    /// and what it does once that changed.
    pub kept: [Rc<RefCell<Spots>>; 2],
    pub changed: Changed,
}

impl Restaged {
    /// Learns where everything is, without what it is away from there.
    fn learn(&mut self, from: Point<Pixels>, now: Instant) -> bool {
        let mut places = Vec::new();
        let mut moved = false;
        type Key = fn(&str) -> String;
        let laid: [(&monitors::Spots, Key); 2] = [
            (&self.spots, desk_group_key),
            (&self.values, desk_value_key),
        ];
        for ((spots, key), kept) in laid.into_iter().zip(&self.kept) {
            let mut found = Spots::new();
            for (reading, at) in spots.borrow().iter() {
                let key = key(reading);
                let away = self.whole.get(&key).copied().unwrap_or_default();
                let origin = at.origin - away.map(px);
                places.push((key, plain(origin)));
                found.push((reading.clone(), Bounds::new(origin - from, at.size)));
            }
            if !same_spots(&kept.borrow(), &found) {
                kept.replace(found);
                moved = true;
            }
        }
        let places = places.iter().map(|(key, at)| (key.as_str(), *at));
        self.glides.settle(places, now);
        moved
    }
}

impl Element for Restaged {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.first.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.first.prepaint(window, cx);
        let (now, armed) = (Instant::now(), self.glides.armed());
        if self.learn(bounds.origin, now) {
            (self.changed)(window, cx);
        }
        if !armed || !self.glides.active(now) {
            return;
        }
        let [_, own] = self.pieces.away(&self.glides, now);
        if let Some(again) = self.again.take() {
            let mut second = again(own, window, cx);
            let space = bounds.size.map(AvailableSpace::Definite);
            second.layout_as_root(space, window, cx);
            second.prepaint_at(bounds.origin, window, cx);
            self.second = Some(second);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let drawn = self.second.as_mut().unwrap_or(&mut self.first);
        drawn.paint(window, cx);
    }
}

impl Desktop {
    /// The monitor `look` has it for the stage, `lifted` out of it; how wide
    /// it is and where the gap `pointed` out is, once it is laid out.
    pub(super) fn restaged(
        &self,
        look: &DesktopMonitor,
        shelves: &[arrange::Shelf],
        extent: Rc<Cell<Option<(f32, f32)>>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Restaged, f32, Staging) {
        let glides = self.editor.glides.clone();
        let pieces = Pieces::of(shelves);
        let [whole, own] = pieces.away(&glides, Instant::now());
        let staging = Staging {
            lifted: self.lifted_pieces(shelves),
            away: own,
            gap: self.editor.pointed,
            ..Default::default()
        };
        let picture = self.desk_picture(look, extent.clone(), Some(staging.clone()), window, cx);
        let owner = cx.entity().downgrade();
        let again: Again = {
            let (owner, look, staging) = (owner.clone(), look.clone(), staging.clone());
            // What it notes was noted by the first.
            let extent = Rc::new(Cell::new(extent.get()));
            Box::new(move |away, window, cx| {
                let staging = Staging {
                    away,
                    gap: None,
                    values: Default::default(),
                    ..staging
                };
                let picture = owner.update(cx, |this, cx| {
                    this.desk_picture(&look, extent, Some(staging), window, cx)
                        .element
                });
                picture.unwrap_or_else(|_| div().into_any_element())
            })
        };
        let changed = Box::new(move |window: &mut Window, cx: &mut App| {
            let owner = owner.clone();
            window.defer(cx, move |_, cx| {
                let _ = owner.update(cx, |this, cx| this.notify_editor(cx));
            });
        });
        let restaged = Restaged {
            first: picture.element,
            again: Some(again),
            second: None,
            pieces,
            glides,
            whole,
            spots: picture.spots,
            values: staging.values.clone(),
            kept: [self.editor.spots.clone(), self.editor.values.clone()],
            changed,
        };
        (restaged, picture.width, staging)
    }

    /// What of the desktop's monitor is dragged, by what it glides under.
    fn lifted_pieces(&self, shelves: &[arrange::Shelf]) -> Vec<String> {
        let Some(lifting) = self.dragged() else {
            return Vec::new();
        };
        match &lifting.what {
            arrange::Subject::Group(id) => {
                let shelf = shelves.iter().find(|shelf| shelf.id == *id);
                let first = shelf.and_then(|shelf| shelf.items.first());
                first
                    .map(|item| desk_group_key(&item.saved.text()))
                    .into_iter()
                    .collect()
            }
            arrange::Subject::Reading(_) => {
                let items = shelves.iter().flat_map(|shelf| &shelf.items);
                items
                    .filter(|item| self.drags(&item.reading))
                    .map(|item| desk_value_key(&desk_name_of(&item.reading, 0)))
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Pieces;
    use crate::frontend::monitor_editor::glide::Glides;
    use gpui_kit::gpui::point;
    use std::time::Instant;

    #[test]
    fn a_value_moves_inside_of_its_group_by_what_the_group_does_not() {
        let pieces = Pieces {
            values: vec![
                ("value:cpu".into(), "group:cpu".into()),
                ("value:gpu".into(), "group:gpu".into()),
            ],
            groups: vec!["group:cpu".into(), "group:gpu".into()],
        };
        let glides = Glides::default();
        let now = Instant::now();
        let at = |cpu: f32, gpu: f32| {
            [
                ("group:cpu", point(0., cpu)),
                ("value:cpu", point(10., cpu + 10.)),
                ("group:gpu", point(0., gpu)),
                ("value:gpu", point(10., gpu + 10.)),
            ]
        };
        glides.settle(at(0., 50.), now);
        assert!(pieces.away(&glides, now).iter().all(|away| away.is_empty()));
        // The groups change places: their values go along with them.
        glides.arm();
        glides.settle(at(50., 0.), now);
        let [whole, own] = pieces.away(&glides, now);
        assert_eq!(whole["value:cpu"], point(0., -50.));
        assert_eq!(own["group:cpu"], point(0., -50.));
        assert_eq!(own.len(), 2);
        // One let go elsewhere comes from there.
        glides.from("value:gpu", point(90., 10.));
        glides.arm();
        glides.settle(at(50., 0.), now);
        let [_, own] = pieces.away(&glides, now);
        assert_eq!(own["value:gpu"], point(80., -50.));
    }
}
