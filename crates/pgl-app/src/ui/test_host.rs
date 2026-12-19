//! A window for layout tests: it sets the rem as the shell does and draws what it is given.
//!
//! `#[gpui::test]` shapes text with a stand-in where every glyph has one width, so a test of
//! whether texts fit would prove nothing. [`run`] builds the test app with the shaper the real
//! app uses, holding only the embedded font.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Context, IntoElement, Pixels, Render, Size, TestAppContext,
    VisualTestContext, Window, px,
};
use gpui_wgpu::CosmicTextSystem;

use crate::theme;

pub struct Host {
    /// The scale factor the window pretends to have (the test platform's own is fixed).
    scale: f32,
    build: Box<dyn Fn() -> AnyElement>,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rem = theme::rem_for_window(window.viewport_size(), self.scale);
        window.set_rem_size(px(rem));
        (self.build)()
    }
}

/// Runs `test` in a GPUI test app that measures text with the embedded font.
pub fn run(test: impl FnOnce(&mut TestAppContext) + 'static) {
    let test = AssertUnwindSafe(test);
    gpui::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let text = Arc::new(CosmicTextSystem::new_without_system_fonts(
                theme::FONT_FAMILY,
            ));
            let mut cx = TestAppContext::build_with_text_system(dispatcher, None, text);
            cx.update(|cx| theme::load_fonts(cx).unwrap());
            let test = test;
            (test.0)(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
        }),
    );
}

/// Opens a `viewport` window at `scale` showing `build` and draws it.
pub fn open(
    cx: &mut TestAppContext,
    viewport: Size<Pixels>,
    scale: f32,
    build: impl Fn() -> AnyElement + 'static,
) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, _| Host {
        scale,
        build: Box::new(build),
    });
    cx.simulate_resize(viewport);
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert_eq!(window.viewport_size(), viewport);
        window.draw(cx).clear(cx);
    });
    cx
}

/// The bounds of the element with this debug selector; fails when it was not drawn.
pub fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} was not drawn"))
}

/// The bounds of the element with this debug selector, when it was drawn (a slider card off the
/// strip is not).
pub fn try_bounds(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector)
}
