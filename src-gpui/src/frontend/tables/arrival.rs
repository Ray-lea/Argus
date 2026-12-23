//! The columns that come into view when the process list takes back the room
//! of its details pane: they fade in (`fade::PaneFade::returned`), while the
//! columns that showed all along only ease to the widths the room gives them.
use super::*;

/// The columns from one on, drawn as opaque as a live transform says.
#[derive(Clone)]
pub(super) struct Arrival {
    first: usize,
    transform: LiveTransform,
}

impl Arrival {
    /// The columns that the list, as it was last laid out, did not show.
    pub(super) fn beyond(state: &TableState<NativeTable>, transform: LiveTransform) -> Self {
        let delegate = state.delegate();
        let columns = delegate.fields.len().min(delegate.columns.len());
        let scrolled: Vec<_> = (1..columns)
            .map(|column| {
                (
                    state.col_width(column).map_or(0., f32::from),
                    delegate.fields[column].end,
                )
            })
            .collect();
        let edge = delegate.horizontal.as_ref().map_or(0., |handle| {
            f32::from(handle.bounds().size.width - handle.offset().x)
        });
        Self {
            first: 1 + first_beyond(&scrolled, edge),
            transform,
        }
    }

    /// What `column` is drawn in while it fades in.
    pub(super) fn of(&self, column: usize) -> Option<&LiveTransform> {
        (column >= self.first && self.transform.get().opacity < 1.).then_some(&self.transform)
    }
}

/// The first of `columns` (each a width, and whether its text ends at its far
/// side) whose text does not show in full, or not at all, short of `edge`.
fn first_beyond(columns: &[(f32, bool)], edge: f32) -> usize {
    let mut start = 0.;
    columns
        .iter()
        .position(|&(width, end)| {
            let text = if end {
                start + width - CELL_PADDING
            } else {
                start
            };
            start += width;
            text > edge
        })
        .unwrap_or(columns.len())
}

impl NativeTable {
    /// A cell's content, fading in with its column if that comes into view.
    pub(super) fn arriving_cell(&self, column: usize, content: AnyElement) -> AnyElement {
        match self.arrival.as_ref().and_then(|arrival| arrival.of(column)) {
            Some(transform) => super::shift::live(
                content,
                transform.clone(),
                super::shift::Anchor::TopLeft,
                Rc::default(),
            )
            .into_any_element(),
            None => content,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::first_beyond;

    #[test]
    fn figures_cut_at_the_edge_arrive_and_text_begun_before_it_stays() {
        // Two columns of figures, a path, figures again.
        let columns = [(80., true), (80., true), (200., false), (80., true)];
        assert_eq!(first_beyond(&columns, 60.), 0);
        // The figures end short of their cell's padding.
        assert_eq!(first_beyond(&columns, 70.), 1);
        assert_eq!(first_beyond(&columns, 140.), 1);
        assert_eq!(first_beyond(&columns, 170.), 3);
        assert_eq!(first_beyond(&columns, 500.), 4);
        assert_eq!(first_beyond(&[], 100.), 0);
    }
}
