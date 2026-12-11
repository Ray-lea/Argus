//! The vendored GPUI's text audit (`Window::request_text_audit`, behind the
//! test control `inspectText`): which text it finds spilling out of its box,
//! cut off or shortened, and which it leaves alone, also in a cached view
//! that a frame would otherwise replay.
use gpui_test::{
    AppContext, AuditedText, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, StyleRefinement, Styled, TestAppContext, Window,
    WindowHandle, div, px,
};

/// Text in each of the places the audit tells apart, 20 px wide boxes.
struct Cases;
impl Render for Cases {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let narrow = || div().w(px(20.)).h(px(20.));
        div()
            .size_full()
            .child(div().child("Fits"))
            .child(narrow().whitespace_nowrap().child("Spills out of its box"))
            .child(
                narrow()
                    .overflow_hidden()
                    .child(div().whitespace_nowrap().child("Cut off by its box")),
            )
            .child(
                narrow()
                    .id("across")
                    .overflow_x_scroll()
                    .child(div().whitespace_nowrap().child("Scrolled out of view")),
            )
            .child(
                narrow().child(
                    div()
                        .w_full()
                        .truncate()
                        .child("Shortened with an ellipsis"),
                ),
            )
            .child(narrow().invisible().child("Hidden from view"))
    }
}

struct Root {
    cases: Entity<Cases>,
}
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            self.cases
                .clone()
                .cached(StyleRefinement::default().w(px(300.)).h(px(300.))),
        )
    }
}

fn open(cx: &mut TestAppContext) -> WindowHandle<Root> {
    cx.add_window(|_, cx| Root {
        cases: cx.new(|_| Cases),
    })
}

/// Draws a frame; with `audit`, one that records its text.
fn frame(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    audit: bool,
) -> Option<Vec<AuditedText>> {
    // Through the window rather than its root view, which the frame renders.
    cx.update_window(window.into(), |_, window, cx| {
        if audit {
            window.request_text_audit();
        } else {
            window.refresh();
        }
        window.draw(cx).clear(cx);
        window.take_text_audit()
    })
    .unwrap()
}

fn find<'a>(texts: &'a [AuditedText], text: &str) -> Option<&'a AuditedText> {
    texts.iter().find(|audited| audited.text.as_ref() == text)
}

#[test]
fn finds_text_that_does_not_fit_where_it_is_drawn() {
    let mut cx = TestAppContext::single();
    let window = open(&mut cx);
    // The first frame caches the view; the audited one renders it again.
    assert!(
        frame(&mut cx, window, false).is_none(),
        "only frames asked for record"
    );
    let texts = frame(&mut cx, window, true).expect("the frame asked for records");

    let fits = find(&texts, "Fits").expect("text that fits is recorded");
    assert!(fits.ink.size.width <= fits.bounds.size.width && fits.shown.is_none());
    assert!(!(fits.cut.left || fits.cut.right || fits.cut.top || fits.cut.bottom));

    let spills = find(&texts, "Spills out of its box").unwrap();
    assert!(spills.ink.right() > spills.bounds.right(), "{spills:?}");
    assert!(!spills.cut.right, "no box hides it: {spills:?}");

    let cut = find(&texts, "Cut off by its box").unwrap();
    assert!(cut.cut.right && !cut.cut.left, "{cut:?}");

    let scrolled = find(&texts, "Scrolled out of view").unwrap();
    assert!(
        !scrolled.cut.right,
        "a scroll container's edge is not a cut: {scrolled:?}"
    );

    let shortened = find(&texts, "Shortened with an ellipsis").unwrap();
    let shown = shortened.shown.as_ref().expect("truncation is recorded");
    assert!(shown.ends_with('…') && shown.len() < shortened.text.len());
    assert!(shortened.ink.right() <= shortened.bounds.right() + px(1.));

    assert!(
        find(&texts, "Hidden from view").is_none(),
        "text that is not painted"
    );

    // The next frame records nothing unless asked again.
    assert!(frame(&mut cx, window, false).is_none());
}

/// One text in a box of the width it holds.
struct Narrowing {
    width: std::rc::Rc<std::cell::Cell<f32>>,
}
impl Render for Narrowing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .w(px(self.width.get()))
                .child(div().w_full().truncate().child(LONG)),
        )
    }
}
const LONG: &str = "Energieverbrauch";

#[test]
fn finds_every_truncation_even_one_as_long_as_the_text() {
    let mut cx = TestAppContext::single();
    let width = std::rc::Rc::new(std::cell::Cell::new(400.));
    let window = cx.add_window({
        let width = width.clone();
        |_, _| Narrowing { width }
    });
    let audit = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.request_text_audit();
            window.draw(cx).clear(cx);
            window.take_text_audit().unwrap()
        })
        .unwrap()
        .into_iter()
        .find(|audited| audited.text.as_ref() == LONG)
        .expect("the text is recorded")
    };
    let full = f32::from(audit(&mut cx).ink.size.width);
    // Narrower a pixel at a time, the ellipsis takes one letter's place after
    // another: three of them leave a text of the same length in bytes.
    let mut as_long = 0;
    for narrower in 1..(full as usize - 10) {
        width.set(full - narrower as f32);
        let audited = audit(&mut cx);
        let Some(shown) = audited.shown.as_ref() else {
            panic!(
                "{} px wide shows only part of the text: {audited:?}",
                width.get()
            )
        };
        as_long += usize::from(shown.len() == LONG.len());
    }
    assert!(
        as_long > 0,
        "no width left a shortened text as long as the full one"
    );
}
