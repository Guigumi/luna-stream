//! RootView: janela principal (abas + conteúdo das abas + overlays condicionais).
//! Home vem de `home::render_home`; Galeria/Ajustes e overlays seguem placeholder
//! até as Tasks 6–7.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Div, FontWeight, IntoElement, ParentElement, Point, Render,
    Role, Size, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div, px,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::home;
use crate::supervisor::{UiCommand, UiSnapshot};
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Home,
    Gallery,
    Settings,
}

pub struct RootView {
    pub snapshot: UiSnapshot,
    pub active_tab: Tab,
    pub popout_open: bool,
    pub calendar_open: bool,
    pub capturing_bind_id: String,
    pub cmd_tx: UnboundedSender<UiCommand>,
}

impl RootView {
    pub fn new(cmd_tx: UnboundedSender<UiCommand>) -> Self {
        Self {
            snapshot: UiSnapshot::default(),
            active_tab: Tab::default(),
            popout_open: false,
            calendar_open: false,
            capturing_bind_id: String::new(),
            cmd_tx,
        }
    }

    pub fn apply_snapshot(&mut self, snap: UiSnapshot) {
        self.snapshot = snap;
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .gap(px(4.))
            .p(px(8.))
            .bg(theme::SURFACE)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(self.tab_button(cx, Tab::Home, "tab-home", "Home"))
            .child(self.tab_button(cx, Tab::Gallery, "tab-gallery", "Galeria"))
            .child(self.tab_button(cx, Tab::Settings, "tab-settings", "Ajustes"))
    }

    fn tab_button(
        &self,
        cx: &mut Context<Self>,
        tab: Tab,
        id: &'static str,
        label: &'static str,
    ) -> impl IntoElement {
        let active = self.active_tab == tab;
        div()
            .id(id)
            .role(Role::Tab)
            .aria_label(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.active_tab = tab;
                cx.notify();
            }))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(4.))
            .bg(if active {
                theme::ACTIVE_MUTED
            } else {
                theme::SURFACE
            })
            .text_color(if active {
                theme::ACTIVE
            } else {
                theme::TEXT_SECONDARY
            })
            .font_weight(if active {
                FontWeight::BOLD
            } else {
                FontWeight::MEDIUM
            })
            .child(label)
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        let placeholder = |title: &'static str| {
            div()
                .flex_1()
                .p(px(12.))
                .child(theme::luna_card(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(12.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(div().text_color(theme::TEXT_SECONDARY).child("Em breve")),
                ))
                .into_any_element()
        };
        match self.active_tab {
            Tab::Home => home::render_home(self, cx),
            Tab::Gallery => placeholder("Galeria"),
            Tab::Settings => placeholder("Ajustes"),
        }
    }

    fn error_banner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .bg(theme::SURFACE_ELEVATED)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .child(self.snapshot.error_banner.clone()),
            )
            .child(
                theme::flat_button("Fechar")
                    .id("error-dismiss")
                    .role(Role::Button)
                    .aria_label("Fechar aviso")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.cmd_tx.send(UiCommand::DismissError);
                        cx.notify();
                    })),
            )
    }

    fn settings_popout(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .top(px(48.))
            .right(px(12.))
            .w(px(360.))
            .child(theme::luna_card(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(12.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Ajustes"))
                    .child(
                        div()
                            .text_color(theme::TEXT_SECONDARY)
                            .child("Conteúdo real nas próximas tasks."),
                    )
                    .child(
                        theme::flat_button("Fechar")
                            .id("settings-popout-close")
                            .role(Role::Button)
                            .aria_label("Fechar ajustes")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.popout_open = false;
                                cx.notify();
                            })),
                    ),
            ))
    }

    fn calendar_popup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .top(px(48.))
            .right(px(12.))
            .w(px(320.))
            .child(theme::luna_card(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(12.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Calendário"))
                    .child(
                        div()
                            .text_color(theme::TEXT_SECONDARY)
                            .child("Conteúdo real nas próximas tasks."),
                    )
                    .child(
                        theme::flat_button("Fechar")
                            .id("calendar-popup-close")
                            .role(Role::Button)
                            .aria_label("Fechar calendário")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.calendar_open = false;
                                cx.notify();
                            })),
                    ),
            ))
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT_PRIMARY)
            .child(self.tab_bar(cx))
            .when(!self.snapshot.error_banner.is_empty(), |this| {
                this.child(self.error_banner(cx))
            })
            .child(self.content(cx))
            .when(self.popout_open, |this| {
                this.child(self.settings_popout(cx))
            })
            .when(self.calendar_open, |this| {
                this.child(self.calendar_popup(cx))
            })
    }
}

/// Abre a janela do app (480×580, spec §2.3). O task devolvido precisa ser
/// awaitado dentro de um `cx.spawn`.
pub fn open_app_window(
    cx: &mut App,
    cmd_tx: UnboundedSender<UiCommand>,
) -> Task<gpui::Result<WindowHandle<RootView>>> {
    cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Luna Stream".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Point::new(px(80.), px(80.)),
                Size::new(px(480.), px(580.)),
            ))),
            ..Default::default()
        },
        move |_window, cx| cx.new(|_| RootView::new(cmd_tx.clone())),
    )
}
