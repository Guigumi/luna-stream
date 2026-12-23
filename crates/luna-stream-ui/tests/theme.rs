use gpui::{
    Context, IntoElement, Render, TestAppContext, VisualTestContext, Window, div, prelude::*, px,
};
use luna_stream_ui::theme;

struct ThemeShowcase;

impl Render for ThemeShowcase {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .bg(theme::BACKGROUND)
            .child(theme::luna_card(div().child("card")))
            .child(theme::pill_badge("pill"))
            .child(theme::flat_button("button"))
            .child(theme::icon_button("play", theme::TEXT_PRIMARY))
            .child(theme::hotkey_chip("save", "ctrl+s"))
            .child(theme::flat_filter_chip("active", true, false))
            .child(theme::flat_filter_chip("inactive", false, false))
            .child(theme::flat_filter_chip("disabled", true, true))
            .child(theme::lucide("play", theme::TEXT_PRIMARY, 18.))
    }
}

#[gpui::test]
async fn theme_builders_render_in_window(cx: &mut TestAppContext) {
    let window = cx
        .update(|cx| cx.open_window(Default::default(), |_, cx| cx.new(|_| ThemeShowcase)))
        .await
        .unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let root = window.root(&mut cx).expect("root view");
    root.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
}
