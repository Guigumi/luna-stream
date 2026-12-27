use gpui::{Context, Render, TestAppContext, Window, div, prelude::*};

struct OkView;

impl Render for OkView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("ok")
    }
}

#[gpui::test]
fn headless_renders(cx: &mut TestAppContext) {
    let entity = cx.new(|_| OkView);
    entity.update(cx, |_, _| {});
}
