//! A window for layout tests: it sets the rem as the shell does and draws what it is given.
//!
//! `#[gpui::test]` shapes text with a stand-in where every glyph has one width, so a test of
//! whether texts fit would prove nothing. [`run`] builds the test app with the shaper the real
//! app uses, holding only the embedded font.

use std::borrow::Cow;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};

use gpui::{
    AnyElement, AnyWindowHandle, Bounds, Context, DevicePixels, Font, FontId, FontMetrics, FontRun,
    GlyphId, Hsla, IntoElement, LineLayout, Pixels, PlatformTextSystem, Render, RenderGlyphParams,
    Size, TestAppContext, TextRenderingMode, VisualTestContext, Window, px,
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

/// The app's own shaper, which draws each glyph's picture once a test. GPUI keeps the pictures per window, so a test
/// that opens hundreds of windows drew the same letters hundreds of times (half of its time); sizes, widths and line
/// breaks come from the real shaper every time.
struct GlyphsOnce {
    real: CosmicTextSystem,
    drawn: Mutex<HashMap<(RenderGlyphParams, Bounds<DevicePixels>), Glyph>>,
}

/// A glyph's picture as the shaper gives it.
type Glyph = (Size<DevicePixels>, Vec<u8>);

impl PlatformTextSystem for GlyphsOnce {
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<Glyph> {
        let mut drawn = self.drawn.lock().unwrap();
        let key = (params.clone(), bounds);
        if let Some(glyph) = drawn.get(&key) {
            return Ok(glyph.clone());
        }
        let glyph = self.real.rasterize_glyph(params, bounds)?;
        drawn.insert(key, glyph.clone());
        Ok(glyph)
    }

    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.real.add_fonts(fonts)
    }
    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn gpui::MissingGlyphSink>>) {
        self.real.set_missing_glyph_sink(sink);
    }
    fn all_font_names(&self) -> Vec<String> {
        self.real.all_font_names()
    }
    fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
        self.real.font_id(descriptor)
    }
    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        self.real.prewarm_fonts(font_ids);
    }
    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.real.font_metrics(font_id)
    }
    fn typographic_bounds(&self, font_id: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.real.typographic_bounds(font_id, glyph)
    }
    fn advance(&self, font_id: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        self.real.advance(font_id, glyph)
    }
    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.real.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        self.real.glyph_raster_bounds(params)
    }
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.real.layout_line(text, font_size, runs)
    }
    fn recommended_rendering_mode(&self, font_id: FontId, size: Pixels) -> TextRenderingMode {
        self.real.recommended_rendering_mode(font_id, size)
    }
    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.real.glyph_dilation_for_color(color)
    }
}

/// Runs `test` in a GPUI test app that measures text with the embedded font.
pub fn run(test: impl FnOnce(&mut TestAppContext) + 'static) {
    let test = AssertUnwindSafe(test);
    gpui::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let text = Arc::new(GlyphsOnce {
                real: CosmicTextSystem::new_without_system_fonts(theme::FONT_FAMILY),
                drawn: Mutex::default(),
            });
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
    let before = cx.windows();
    let (_, cx) = cx.add_window_view(|_, _| Host {
        scale,
        build: Box::new(build),
    });
    close(cx, before);
    cx.simulate_resize(viewport);
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert_eq!(window.viewport_size(), viewport);
        window.draw(cx).clear(cx);
    });
    cx
}

/// Closes the windows a test is done with. The test app draws every open window that is dirty after every step, so a
/// test that opens one window a state (hundreds) would draw all the earlier ones again and again.
pub fn close(cx: &mut TestAppContext, windows: Vec<AnyWindowHandle>) {
    for window in windows {
        window
            .update(cx, |_, window, _| window.remove_window())
            .expect("an open window");
    }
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
