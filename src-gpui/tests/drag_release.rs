//! Internal drags of the vendored GPUI (`app/argus_drag.rs`): besides mouse
//! up, a drag ends when a move arrives with no button held (the button went
//! up in another window, such as a screenshot tool's) and when its window
//! stops being active. Either counts as a cancelled drag.
use gpui_test::{
    AppContext, Context, DragMoveEvent, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// `cancelled_drags` is a process-wide counter, so these tests take turns.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Payload;

struct Ghost;
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A 100 px square that can be dragged, counting the drag moves it sees.
struct Source {
    moves: Rc<Cell<usize>>,
}
impl Render for Source {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let moves = self.moves.clone();
        div().size_full().child(
            div()
                .id("source")
                .w(px(100.))
                .h(px(100.))
                .on_drag(Payload, |_, _, _, cx| cx.new(|_| Ghost))
                .on_drag_move(move |_: &DragMoveEvent<Payload>, _, _| moves.set(moves.get() + 1)),
        )
    }
}

/// A window with a drag under way, and its count of drag moves.
fn dragging(cx: &mut TestAppContext) -> (VisualTestContext, Rc<Cell<usize>>) {
    let moves = Rc::new(Cell::new(0));
    let window = cx.add_window({
        let moves = moves.clone();
        |_, _| Source { moves }
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
    visual.simulate_mouse_down(
        point(px(10.), px(10.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    visual.simulate_mouse_move(
        point(px(40.), px(40.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    visual.update(|window, cx| window.draw(cx).clear(cx));
    visual.simulate_mouse_move(
        point(px(50.), px(50.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(
        visual.update(|_, cx| cx.has_active_drag()),
        "the drag did not start"
    );
    (visual, moves)
}

#[test]
fn a_move_with_no_button_held_cancels_the_drag_before_it_is_dispatched() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let mut cx = TestAppContext::single();
    let (mut visual, moves) = dragging(&mut cx);
    let cancelled = visual.update(|_, cx| cx.cancelled_drags());
    let seen = moves.get();
    visual.simulate_mouse_move(point(px(60.), px(60.)), None, Modifiers::default());
    assert!(!visual.update(|_, cx| cx.has_active_drag()));
    assert_eq!(
        moves.get(),
        seen,
        "the drag listener saw a move with no button"
    );
    assert_eq!(visual.update(|_, cx| cx.cancelled_drags()), cancelled + 1);
}

#[test]
fn moves_with_the_button_held_keep_the_drag() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let mut cx = TestAppContext::single();
    let (mut visual, _) = dragging(&mut cx);
    let cancelled = visual.update(|_, cx| cx.cancelled_drags());
    visual.simulate_mouse_move(
        point(px(70.), px(70.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(visual.update(|_, cx| cx.has_active_drag()));
    // A mouse up ends it as before, and is not a cancellation.
    visual.simulate_mouse_up(
        point(px(70.), px(70.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(!visual.update(|_, cx| cx.has_active_drag()));
    assert_eq!(visual.update(|_, cx| cx.cancelled_drags()), cancelled);
}

#[test]
fn a_cancelled_drag_is_local_to_its_app() {
    let mut cx = TestAppContext::single();
    let other = cx.new_app();
    let (mut visual, _) = dragging(&mut cx);
    let before = other.read(|app| app.cancelled_drags());
    visual.deactivate_window();
    assert!(!visual.update(|_, app| app.has_active_drag()));
    assert_eq!(other.read(|app| app.cancelled_drags()), before);
}

#[test]
fn a_window_that_stops_being_active_cancels_the_drag() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let mut cx = TestAppContext::single();
    let (mut visual, _) = dragging(&mut cx);
    let cancelled = visual.update(|_, cx| cx.cancelled_drags());
    visual.deactivate_window();
    assert!(!visual.update(|_, cx| cx.has_active_drag()));
    assert_eq!(visual.update(|_, cx| cx.cancelled_drags()), cancelled + 1);
}
