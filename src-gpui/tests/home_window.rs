//! An entity kept in one window by the vendored GPUI
//! (`app/argus_home_window.rs`): another window that draws it neither takes
//! its updates over nor ends them as it closes.
use gpui_test::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, TestAppContext,
    VisualTestContext, Window, div,
};

struct State(usize);

/// A window that reads the state as it draws.
struct Shows(Entity<State>);
impl Render for Shows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().child(self.0.read(cx).0.to_string())
    }
}

#[test]
fn a_second_window_that_draws_an_entity_leaves_it_with_its_own() {
    let mut cx = TestAppContext::single();
    let state = cx.new(|_| State(1));
    let shows = |cx: &mut TestAppContext| {
        let state = state.clone();
        let window = cx.add_window(|_, _| Shows(state));
        VisualTestContext::from_window(window.into(), cx)
    };
    let mut main = shows(&mut cx);
    let mut second = shows(&mut cx);
    let home = main.update(|window, cx| {
        let home = window.window_handle().window_id();
        cx.keep_in_window(state.entity_id(), home);
        home
    });
    // The second one draws last.
    main.update(|window, cx| window.draw(cx).clear(cx));
    second.update(|window, cx| window.draw(cx).clear(cx));

    let updated_in = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let state = state.downgrade();
            state.update_in(cx, |_, window, _| window.window_handle().window_id())
        })
    };
    assert_eq!(updated_in(&mut cx).unwrap(), home);
    second.update(|window, _| window.remove_window());
    assert_eq!(updated_in(&mut cx).unwrap(), home);
}
