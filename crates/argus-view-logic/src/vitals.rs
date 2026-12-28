//! Process overview heights in logical pixels. Stored heights exclude the
//! splitter gap, while the table and the pointer both track its lower edge.

pub const GAP: f32 = 10.;
pub const MIN: f32 = 56.;

pub fn saved(height: f32, maximum: f32) -> f32 {
    if height.is_finite() {
        height.round().clamp(MIN, maximum)
    } else {
        maximum
    }
}

/// The tallest cards that fit in `limit`, which includes the splitter gap.
/// Rounding up past a fractional limit, or saving the full maximum in a
/// short window, would immediately hide the band.
pub fn largest(limit: f32, maximum: f32) -> f32 {
    saved((limit - GAP).floor(), maximum)
}

/// While dragging, follow the pointer all the way to zero. Only a release
/// below half the minimum card height changes the preference to hidden.
pub fn release(total: f32, maximum: f32) -> Option<f32> {
    let height = total - GAP;
    (height >= MIN / 2.).then(|| saved(height, maximum))
}

/// Vertical layout shared by the chart overlay and its pointer targets.
#[derive(Clone, Copy)]
pub struct CardFit {
    pub top: f32,
    pub small: f32,
    pub figure_limit: f32,
    pub unit_limit: f32,
    pub readings: f32,
}

impl CardFit {
    pub fn new(height: f32, maximum: f32, small: f32) -> Self {
        let fraction = ((height - MIN) / (maximum - MIN)).clamp(0., 1.);
        let fade = ((height - 70.) / 16.).clamp(0., 1.);
        Self {
            top: 4. + 7. * fraction,
            small: small.min((height * 0.145).max(11.)),
            figure_limit: (height * 0.5 - 10.).max(21.),
            unit_limit: (height * 0.19).max(11.),
            readings: fade * fade * (3. - 2. * fade),
        }
    }

    pub fn gap(&self, height: f32, figure: f32) -> f32 {
        // Once the readings have faded, leave the name and figure apart.
        let lines = self.small * 2.8 + figure * 1.05;
        ((height.max(70.) - self.top - 4. - lines) / 2.).clamp(0., 5.)
    }
}

#[cfg(test)]
mod tests {
    use super::{CardFit, GAP, MIN, largest, release, saved};

    #[test]
    fn the_largest_height_never_exceeds_the_room_above_the_table() {
        assert_eq!(largest(GAP + 128., 128.), 128.);
        assert_eq!(largest(GAP + 400., 128.), 128.);
        assert_eq!(largest(GAP + 91.6, 128.), 91.);
        assert_eq!(largest(GAP + MIN, 128.), MIN);
        // No splitter is offered here; the result still has to be a height.
        assert_eq!(largest(0., 128.), MIN);
    }

    #[test]
    fn dragging_releases_to_hidden_compact_or_a_bounded_height() {
        assert_eq!(release(0., 128.), None);
        assert_eq!(release(GAP + 27.9, 128.), None);
        assert_eq!(release(GAP + 28., 128.), Some(MIN));
        assert_eq!(release(GAP + 91.6, 128.), Some(92.));
        assert_eq!(release(550., 128.), Some(128.));
        assert_eq!(saved(f32::NAN, 128.), 128.);
        assert_eq!(saved(0., 128.), MIN);
    }

    #[test]
    fn largest_font_keeps_the_main_reading_and_fades_the_rest_before_clipping() {
        let mut previous = 0.;
        for h in 56..=128 {
            let height = h as f32;
            let fit = CardFit::new(height, 128., 12. * 20. / 13.);
            let figure = fit.figure_limit.min(34. * 20. / 13.);
            let gap = fit.gap(height, figure);
            let mut used = fit.top + fit.small * 1.4 + gap + figure * 1.05;
            if fit.readings > 0. {
                used += gap + fit.small * 1.4;
            }
            assert!(used <= height - 2., "{height}: {used}");
            assert!(fit.readings >= previous);
            previous = fit.readings;
        }
        assert_eq!(CardFit::new(MIN, 128., 12.).readings, 0.);
        assert_eq!(previous, 1.);
    }
}
