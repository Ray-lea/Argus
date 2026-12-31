//! A ring filled as far as a value goes towards its limit.
use super::*;

/// A ring `size` pixels across and `stroke` thick, filled clockwise from
/// the top to `fraction`.
pub(super) fn ring(
    [size, stroke]: [f32; 2],
    fraction: Option<f64>,
    color: Hsla,
    track: Hsla,
) -> Canvas<()> {
    let fraction = fraction.unwrap_or(0.).clamp(0., 1.) as f32;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let center = bounds.center();
            let radius = f32::from(bounds.size.width) / 2. - stroke / 2.;
            let at = |angle: f32, radius: f32| {
                point(
                    center.x + px(radius * angle.cos()),
                    center.y + px(radius * angle.sin()),
                )
            };
            let tau = std::f32::consts::TAU;
            let arc = |from: f32, sweep: f32| {
                let mut path = PathBuilder::stroke(px(stroke));
                let steps = ((sweep / tau) * 72.).ceil().max(2.) as usize;
                for step in 0..=steps {
                    let point = at(from + sweep * step as f32 / steps as f32, radius);
                    if step == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
                path.build().ok()
            };
            // Round ends, as the strokes end square.
            let dot = |angle: f32| {
                let middle = at(angle, radius);
                let mut path = PathBuilder::fill();
                for step in 0..=24 {
                    let around = tau * step as f32 / 24.;
                    let point = point(
                        middle.x + px(stroke / 2. * around.cos()),
                        middle.y + px(stroke / 2. * around.sin()),
                    );
                    if step == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
                path.close();
                path.build().ok()
            };
            if let Some(path) = arc(0., tau) {
                window.paint_path(path, track);
            }
            if fraction > 0. {
                let start = -tau / 4.;
                let sweep = tau * fraction;
                if let Some(path) = arc(start, sweep) {
                    window.paint_path(path, color);
                }
                for angle in [start, start + sweep] {
                    if let Some(path) = dot(angle) {
                        window.paint_path(path, color);
                    }
                }
            }
        },
    )
    .size(px(size))
    .flex_none()
}
