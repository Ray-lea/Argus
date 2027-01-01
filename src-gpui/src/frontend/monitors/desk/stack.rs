//! Two rates over one another in a strip, in columns: what each starts with,
//! its figure, to the right, and its unit. A column is as wide as the wider
//! of the two at its widest, so that nothing moves with the values.
use super::*;

/// How two rates are written.
#[derive(Clone, Copy)]
pub(super) struct Lettering {
    pub face: Face,
    /// The figures' weight, and the units'.
    pub weights: [FontWeight; 2],
    /// How large what they start with is, and its weight.
    pub mark: (f32, FontWeight),
}

/// A rate's texts: what it starts with, its value and the widest that gets.
pub(super) struct Texts<'a> {
    pub mark: &'a str,
    pub value: &'a str,
    pub widest: &'a str,
}

/// What one of them is drawn with.
pub(super) struct Line {
    pub mark: Div,
    pub figure: Div,
    pub unit: Div,
    /// ▲ past a limit.
    pub warning: Option<Div>,
}

const AFTER_MARK: f32 = 4.;
const BEFORE_UNIT: f32 = 3.;
/// ▲, and what lies between it and the unit before it.
pub(super) const WARNING: f32 = 8.;
const BEFORE_WARNING: f32 = 3.;

/// A rate's figure and its unit; all of it a figure where there is no unit,
/// as for the dash of one unknown.
pub(super) fn parted(text: &str) -> (String, String) {
    match pieces(text).as_slice() {
        [(figure, false), (unit, true)] => (figure.clone(), unit.clone()),
        _ => (text.to_owned(), String::new()),
    }
}

/// How wide the columns of two rates are.
pub(super) struct Columns {
    mark: f32,
    figure: f32,
    unit: f32,
}

impl Columns {
    /// Those of `rates`; with room for ▲ where either can be past a limit,
    /// `warned`.
    pub fn of(
        rates: [Texts; 2],
        letters: Lettering,
        warned: bool,
        window: &Window,
        cx: &App,
    ) -> Self {
        let scale = window.scale_factor();
        let Lettering {
            face,
            weights: [figures, units],
            mark: (size, heavy),
        } = letters;
        let mut columns = Self {
            mark: 0.,
            figure: 0.,
            unit: 0.,
        };
        for rate in rates {
            let mark = text_width(rate.mark, size, heavy, false, window, cx);
            columns.mark = columns.mark.max(mark);
            for text in [rate.widest, rate.value] {
                let (figure, unit) = parted(text);
                let figure = text_width(&figure, face.figure, figures, face.display, window, cx);
                let unit = text_width(&unit, face.unit, units, false, window, cx);
                columns.figure = columns.figure.max(figure);
                columns.unit = columns.unit.max(unit);
            }
        }
        if warned {
            columns.unit += BEFORE_WARNING + WARNING;
        }
        Self {
            mark: whole_pixels(columns.mark, scale),
            figure: whole_pixels(columns.figure, scale),
            unit: whole_pixels(columns.unit, scale),
        }
    }

    /// One of the two, `high`.
    pub fn line(&self, high: f32, line: Line) -> Div {
        let value = div()
            .flex()
            .flex_none()
            .items_baseline()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .w(px(self.figure))
                    .child(line.figure),
            )
            .when(self.unit > 0., |value| {
                value.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_baseline()
                        .ml(px(BEFORE_UNIT))
                        .w(px(self.unit))
                        .child(line.unit)
                        .children(
                            line.warning
                                .map(|mark| mark.ml(px(BEFORE_WARNING)).self_center()),
                        ),
                )
            });
        div()
            .flex()
            .flex_none()
            .items_baseline()
            .h(theme::font(high))
            .line_height(theme::font(high))
            .when(self.mark > 0., |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(px(self.mark))
                        .mr(px(AFTER_MARK))
                        .child(line.mark),
                )
            })
            .child(left_to_right(value).flex_none())
    }
}

#[cfg(test)]
mod tests {
    use super::parted;

    #[test]
    fn a_rate_has_a_figure_and_a_unit_in_any_format() {
        let of = |text: &str| parted(text);
        let both = |figure: &str, unit: &str| (figure.to_owned(), unit.to_owned());
        assert_eq!(of("69.0 MB/s"), both("69.0", "MB/s"));
        assert_eq!(of("1023,9 MiB/s"), both("1023,9", "MiB/s"));
        assert_eq!(of("999M"), both("999", "M"));
        assert_eq!(of("12.5"), both("12.5", ""));
        assert_eq!(of("—"), both("—", ""));
    }
}
