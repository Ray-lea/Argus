//! The outline the vendored GPUI paints on the control that holds the keyboard
//! (`elements/div/argus_focus.rs`): only while keys are in use, only on what
//! Enter and Space activate, and not where an element styles its own focus.
use gpui_test::{
    Context, FocusOutline, Hsla, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
    rgb,
};

fn colors() -> FocusOutline {
    FocusOutline {
        outer: rgb(0x112233).into(),
        inner: rgb(0xddeeff).into(),
    }
}

/// Three focusable boxes in the order Tab takes them: a control, one that
/// styles its own focus, and one that nothing activates.
struct Controls;
impl Render for Controls {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                div()
                    .id("control")
                    .tab_index(0)
                    .size(px(40.))
                    .rounded(px(4.))
                    .on_click(|_, _, _| {})
                    // Covers the control: the outline is painted over it.
                    .child(div().size_full().bg(rgb(0x445566))),
            )
            .child(
                div()
                    .id("own-style")
                    .tab_index(0)
                    .size(px(40.))
                    .on_click(|_, _, _| {})
                    .focus_visible(|style| style.bg(rgb(0x778899))),
            )
            .child(div().id("no-action").tab_index(0).size(px(40.)))
    }
}

fn open(outlined: bool) -> (TestAppContext, VisualTestContext) {
    let mut cx = TestAppContext::single();
    if outlined {
        cx.update(|cx| cx.set_global(colors()));
    }
    let window = cx.add_window(|_, _| Controls);
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    (cx, visual)
}

/// The outline's lines in the order painted: each one's colour, top edge and
/// width in px. The scene keeps a hollow quad as four strips of equal bounds.
fn lines(visual: &mut VisualTestContext) -> Vec<(Hsla, f32, f32)> {
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let FocusOutline { outer, inner } = colors();
        let mut lines: Vec<_> = window
            .painted_quads()
            .iter()
            .filter(|quad| [outer, inner].contains(&quad.border_color))
            .map(|quad| {
                let top = quad.bounds.origin.y.as_f32() / scale;
                let width = quad.border_widths.top.as_f32() / scale;
                (quad.border_color, top, width)
            })
            .collect();
        lines.dedup();
        lines
    })
}

fn focus_next(visual: &mut VisualTestContext) {
    // A key that nothing takes puts keys in use, as Tab's own press does.
    visual.simulate_keystrokes("f13");
    visual.update(|window, cx| window.focus_next(cx));
    visual.run_until_parked();
}

#[test]
fn the_focused_control_is_outlined_over_its_content_while_keys_are_in_use() {
    let (_cx, mut visual) = open(true);
    assert_eq!(lines(&mut visual), [], "nothing has the focus yet");

    focus_next(&mut visual);
    let FocusOutline { outer, inner } = colors();
    assert_eq!(
        lines(&mut visual),
        [(outer, 0., 2.), (inner, 2., 1.)],
        "both lines lie inside the control"
    );
    let last = visual.update(|window, _| window.painted_quads().last().cloned().unwrap());
    assert_eq!(last.border_color, inner, "the content covers the outline");

    // The pointer takes over: the control keeps the focus without its outline.
    visual.simulate_mouse_move(point(px(300.), px(300.)), None, Modifiers::default());
    assert_eq!(lines(&mut visual), []);
}

#[test]
fn an_element_with_its_own_focus_style_or_no_action_is_not_outlined() {
    let (_cx, mut visual) = open(true);
    focus_next(&mut visual);
    assert_eq!(lines(&mut visual).len(), 2);
    for place in ["own-style", "no-action"] {
        focus_next(&mut visual);
        assert_eq!(lines(&mut visual), [], "{place}");
    }
}

#[test]
fn nothing_is_outlined_until_the_application_sets_the_colours() {
    let (_cx, mut visual) = open(false);
    focus_next(&mut visual);
    assert_eq!(lines(&mut visual), []);
}
