//! The gaps a lane's line breaks for, hatched and named in the curve's
//! texture while the window glides (`charts::Hatch`); the lane lays them out
//! itself otherwise (`history_lane`).
use super::*;

/// A gap's name is drawn when the gap is wider than this, logical pixels.
pub(super) const NAMED_WIDTH: f32 = 58.;
/// The hatching's opacity, in the faint text colour.
pub(super) const HATCH_ALPHA: f32 = 0.22;
/// The names' size, before the chosen font size scales it.
pub(super) const NAME_SIZE: f32 = 11.;

/// A gap's name drawn into the texture, for assistive technology.
pub(super) struct Named {
    pub(super) text: String,
    /// The time its middle is at, and its width and line height, logical pixels.
    pub(super) at: f64,
    pub(super) width: f32,
    pub(super) line: f32,
}

/// Where a gap's name goes in the texture, as a time: in the middle of a gap
/// up to twice `reach` wide, else `reach` before its end, where it has come
/// in from the right and stays in view longest. The texture moves as one, so
/// the name keeps to its gap, where on the page it kept to the middle of the
/// part shown. `reach` is a quarter of the plot, or half the name and its
/// margins where that is more.
pub(super) fn name_at((from, to): (f64, f64), span: f64, plot_width: f32, name_width: f32) -> f64 {
    let wide = ((to - from) / span * f64::from(plot_width)) as f32;
    let reach = (name_width / 2. + 24.).max(plot_width / 4.);
    to - f64::from((wide / 2.).min(reach)) / f64::from(plot_width) * span
}

/// The shown gaps of `points` as hatched stretches of the plot's time,
/// named where wide enough (`NAMED_WIDTH`), for a window `span` long shown
/// `plot_width` wide.
pub(super) fn gap_hatch(
    points: &Points,
    span: f64,
    plot_width: f32,
    faint: Hsla,
    window: &Window,
    cx: &App,
) -> (charts::Hatch, Vec<Named>) {
    let scale = window.scale_factor();
    let size = theme::font(NAME_SIZE);
    let mut bands = Vec::new();
    let mut labels = Vec::new();
    let mut named = Vec::new();
    for gap in points.shown_gaps() {
        let band = (gap.from as f64, gap.to as f64);
        if band.1 <= band.0 {
            continue;
        }
        bands.push(band);
        if ((band.1 - band.0) / span) as f32 * plot_width <= NAMED_WIDTH {
            continue;
        }
        let text = label(gap.reason.key());
        let Some(image) = charts::label_image(&text, size, faint, window, cx) else {
            continue;
        };
        let layout = window.text_system().layout_line(
            &text,
            size,
            &[theme::text_run(&text, FontWeight::NORMAL, cx)],
            None,
        );
        let width = image.advance / scale;
        let at = name_at(band, span, plot_width, width);
        labels.push(charts::HatchLabel {
            band,
            at,
            // A line box centred in the plot: its baseline below the middle
            // by half of what the ascent exceeds the descent by.
            lift: f32::from(layout.ascent - layout.descent) / 2.,
            image,
        });
        named.push(Named {
            text,
            at,
            width,
            line: f32::from(size) * theme_line_height(),
        });
    }
    (
        charts::Hatch {
            bands,
            color: faint.opacity(HATCH_ALPHA),
            scale,
            labels,
        },
        named,
    )
}

/// The interface's line height, per pixel of text size.
fn theme_line_height() -> f32 {
    match theme::line_height() {
        gpui_kit::gpui::DefiniteLength::Fraction(fraction) => fraction,
        _ => 1.4,
    }
}

#[cfg(test)]
mod tests {
    use super::name_at;

    #[test]
    fn a_name_keeps_to_the_middle_of_a_short_gap_and_the_end_of_a_long_one() {
        // A 300 s window 1200 px wide: 4 px a second.
        assert_eq!(name_at((100., 130.), 300., 1200., 60.), 115.);
        // 300 px is a quarter of the plot: a gap twice that long is the longest
        // named in its middle.
        assert_eq!(name_at((0., 150.), 300., 1200., 60.), 75.);
        assert_eq!(name_at((0., 250.), 300., 1200., 60.), 175.);
        // A narrow plot keeps a long name clear of the gap's end.
        assert_eq!(
            name_at((0., 250.), 300., 200., 100.),
            250. - 74. / 200. * 300.
        );
    }
}
