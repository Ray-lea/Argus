//! Exercise the exact vendored cache with the same GPUI style types as the app.
pub use gpui_kit::gpui::{FontWeight, Refineable, TextAlign, TextStyle, TextStyleRefinement, px};

#[path = "../../vendor/gpui-pre/src/text_style_stack.rs"]
mod text_style_stack;

#[test]
fn text_align_reads_nearest_refinement_without_materializing_styles() {
    let mut stack = text_style_stack::TextStyleStack::default();
    assert_eq!(stack.text_align(), TextAlign::Left);
    stack.push(TextStyleRefinement {
        text_align: Some(TextAlign::Right),
        ..Default::default()
    });
    stack.push(TextStyleRefinement::default());
    assert_eq!(stack.text_align(), TextAlign::Right);
    stack.pop();
    stack.pop();
    assert_eq!(stack.text_align(), TextAlign::Left);
}
