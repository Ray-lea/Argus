/// The processors' grid: the room it has and what a card needs.
pub struct CoreGrid {
    pub count: usize,
    pub width: f32,
    /// The height the grid has before the page scrolls.
    pub height: f32,
    /// The narrowest card with its whole caption on one line, and with its
    /// caption short of the frequency.
    pub caption_width: f32,
    pub short_caption_width: f32,
    /// The narrowest card, its caption hidden.
    pub plot_width: f32,
    /// The lowest plot before the page scrolls.
    pub plot_height: f32,
    /// The caption's row above the plot, zero when captions are turned off.
    pub header_height: f32,
    pub gap: f32,
}

/// What a card's caption shows, from the most to the least.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoreCaption {
    /// Number, frequency and load.
    Full,
    /// Number and load.
    Short,
    /// None: the plot takes the caption's row.
    Hidden,
}

/// The cards in so many columns and rows, what their captions show, and the
/// lowest the rows go before the page scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoreArrangement {
    pub columns: usize,
    pub rows: usize,
    pub caption: CoreCaption,
    pub row_min: f32,
}

impl CoreGrid {
    /// The most columns of cards no narrower than the least plot.
    fn column_limit(&self) -> usize {
        (((self.width + self.gap) / (self.plot_width + self.gap)).floor() as usize)
            .max(1)
            .min(self.count.max(1))
    }

    /// A card's width in `columns`.
    pub fn card_width(&self, columns: usize) -> f32 {
        let columns = columns.max(1) as f32;
        (self.width - (columns - 1.) * self.gap) / columns
    }

    /// The lowest plot `width` wide before the page scrolls: no lower than
    /// `plot_height`, and no flatter than `CORE_PLOT_FLATTEST` until it is
    /// tall enough to read.
    fn plot_min(&self, width: f32) -> f32 {
        self.plot_height
            .max((width / CORE_PLOT_FLATTEST).min(CORE_PLOT_TALL_ENOUGH))
    }

    /// The cards in `columns`. The caption shows where the card is wide
    /// enough for it and the room leaves its row above a plot of readable
    /// shape; otherwise the plot takes the row.
    pub fn arrangement(&self, columns: usize) -> CoreArrangement {
        let columns = columns.max(1);
        let rows = self.count.div_ceil(columns).max(1);
        let width = self.card_width(columns);
        let share = (self.height - (rows - 1) as f32 * self.gap) / rows as f32;
        let plot = self.plot_min(width);
        let caption = if self.header_height > 0.
            && width >= self.short_caption_width
            && share >= self.header_height + plot
        {
            if width >= self.caption_width {
                CoreCaption::Full
            } else {
                CoreCaption::Short
            }
        } else {
            CoreCaption::Hidden
        };
        let header = if caption == CoreCaption::Hidden {
            0.
        } else {
            self.header_height
        };
        CoreArrangement {
            columns,
            rows,
            caption,
            row_min: header + plot,
        }
    }

    /// The height available to the curve below the caption.
    fn curve_height(&self, arrangement: &CoreArrangement) -> f32 {
        let rows = arrangement.rows as f32;
        let share = (self.height - (rows - 1.) * self.gap) / rows;
        let header = if arrangement.caption == CoreCaption::Hidden {
            0.
        } else {
            self.header_height
        };
        share.max(arrangement.row_min) - header
    }

    fn tall(&self, arrangement: &CoreArrangement) -> bool {
        self.curve_height(arrangement) > self.card_width(arrangement.columns) * CORE_PLOT_BALANCED
    }

    /// How readable `arrangement` is: its plots' size, less for text it
    /// hides, empty slots and scrolling.
    fn score(&self, arrangement: &CoreArrangement) -> f32 {
        let CoreArrangement {
            columns,
            rows,
            caption,
            row_min,
        } = *arrangement;
        let plot = self.curve_height(arrangement);
        let mut score = (self.card_width(columns) / CORE_PLOT_BALANCED).min(plot);
        score *= match caption {
            CoreCaption::Full => 1.,
            CoreCaption::Short => CORE_CAPTION_SHORT,
            CoreCaption::Hidden if self.header_height > 0. => CORE_CAPTION_HIDDEN,
            CoreCaption::Hidden => 1.,
        };
        let empty = rows * columns - self.count;
        if empty > 0 {
            // A last row of a few cards keeps less than one with a single gap.
            score *= CORE_GRID_GAPPED * (1. - 0.5 * empty as f32 / columns as f32);
        }
        let needed = rows as f32 * (row_min + self.gap) - self.gap;
        if needed > self.height {
            // Scrolling hides part of the grid: the more, the worse.
            score *= (self.height.max(0.) / needed).powi(3);
        }
        score
    }
}

/// A plot this many times as wide as it is tall is as readable as it gets
/// for its height: wider ones count by their height, taller ones by their
/// width (the native task manager's are about as wide).
const CORE_PLOT_BALANCED: f32 = 1.4;
/// The flattest a plot gets before the page scrolls: past it, curves read as
/// lines.
#[cfg(test)]
pub(super) const CORE_PLOT_FLATTEST: f32 = 2.8;
#[cfg(not(test))]
const CORE_PLOT_FLATTEST: f32 = 2.8;
/// A plot this tall reads well however wide it is.
const CORE_PLOT_TALL_ENOUGH: f32 = 64.;
/// What a card keeps of its plot size when its caption leaves out the
/// frequency, or hides: a caption hides only for much larger plots.
const CORE_CAPTION_SHORT: f32 = 0.93;
const CORE_CAPTION_HIDDEN: f32 = 0.72;
/// What a grid with empty slots keeps of its plot size when compared with a
/// full one: a full grid is chosen unless its plots are much smaller.
const CORE_GRID_GAPPED: f32 = 0.8;

/// The columns of the processors' grid under the overall graph.
const CORE_OVERVIEW_COLUMNS: usize = 4;

/// The processors' grid under the overall graph: always as many columns
/// (fewer only for fewer processors, or cards narrower than the least plot),
/// so that more processors add rows. The page scrolls to them, and the
/// overall graph above shows the load at a readable size: the height does
/// not hide captions, and the rows go as low as the least plot, which keeps
/// the figures below near.
pub fn core_overview_grid(size: &CoreGrid) -> CoreArrangement {
    let columns = size.column_limit().min(CORE_OVERVIEW_COLUMNS);
    let width = size.card_width(columns);
    let caption = if size.header_height <= 0. || width < size.short_caption_width {
        CoreCaption::Hidden
    } else if width < size.caption_width {
        CoreCaption::Short
    } else {
        CoreCaption::Full
    };
    let header = if caption == CoreCaption::Hidden {
        0.
    } else {
        size.header_height
    };
    CoreArrangement {
        columns,
        rows: size.count.div_ceil(columns).max(1),
        caption,
        row_min: header + size.plot_height,
    }
}

/// Prefer full rows of readable plots; keep a near-equal layout while
/// resizing. Cards go narrower than their caption, leaving out the frequency
/// and then the whole caption, so that a small area takes more columns of
/// plots of a readable shape (as the native task manager's) rather than
/// fewer columns of flat strips. Empty slots remain where no full grid fits
/// with plots of a readable shape (a prime count, or one whose divisors are
/// all too wide or too tall), or where its plots would be much smaller.
/// Where nothing fits the height, the grid that needs the least scrolling.
pub fn core_grid_columns(size: &CoreGrid, previous: usize) -> CoreArrangement {
    if size.count <= 1 || size.width <= 0. {
        return size.arrangement(1);
    }
    let limit = size.column_limit();
    let mut best = size.arrangement(limit);
    let mut best_score = 0.;
    for columns in 1..=limit {
        let arrangement = size.arrangement(columns);
        let score = size.score(&arrangement);
        if score > best_score {
            best = arrangement;
            best_score = score;
        }
    }
    if previous > 0 && previous <= limit && previous != best.columns {
        let current = size.arrangement(previous);
        let score = size.score(&current);
        // A small dead band prevents one-pixel drags from repeatedly moving
        // cores. Leave tall, narrow plots as soon as wider ones win, but
        // require the full margin to switch back to the narrow ones.
        if score > 0. && best_score <= score * 1.08 {
            let current_tall = size.tall(&current);
            if current_tall != size.tall(&best) {
                return if current_tall { best } else { current };
            }
            if current.caption <= best.caption {
                return current;
            }
        }
    }
    // With no room at all, the fewest rows.
    best
}
