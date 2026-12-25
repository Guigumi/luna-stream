//! RootView: janela principal (abas + conteúdo das abas + overlays condicionais).
//! Home vem de `home::render_home` e a Galeria de `gallery_view::render_gallery`;
//! os Ajustes vivem no dropdown `settings::render_popout` (aberto pela engrenagem).

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Div, FontWeight, IntoElement, ParentElement, Render, Role,
    Size, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
    div, px,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::config::UiPreferences;
use crate::gallery::MediaKind;
use crate::gallery_view;
use crate::home;
use crate::settings;
use crate::supervisor::{UiCommand, UiSnapshot};
use crate::theme;
use crate::widgets;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Home,
    Gallery,
}

/// Abas internas do dropdown de Ajustes (engrenagem).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoutTab {
    #[default]
    Geral,
    Video,
    Audio,
    Atalhos,
}

/// Estado interativo do popup de calendário: mês exibido + seleção de data.
#[derive(Debug, Clone, Default)]
pub struct CalendarState {
    pub view_year: i32,
    pub view_month: u32,
    pub start: String,
    pub end: String,
    pub pending: bool,
}

pub struct RootView {
    pub snapshot: UiSnapshot,
    pub active_tab: Tab,
    pub popout_open: bool,
    pub calendar_open: bool,
    pub capturing_bind_id: String,
    pub cmd_tx: UnboundedSender<UiCommand>,
    pub filter_menu_open: bool,
    pub filter_kind: Option<MediaKind>,
    pub filter_format: Option<String>,
    pub calendar: CalendarState,
    /// Id do `Select` com a lista de opções expandida (aba Ajustes/popout).
    pub open_select: Option<String>,
    /// Observer de teclado registrado uma vez; alimenta a captura de atalhos.
    key_sub: Option<Subscription>,
    pub popout_tab: PopoutTab,
}

impl RootView {
    pub fn new(cmd_tx: UnboundedSender<UiCommand>) -> Self {
        Self {
            snapshot: UiSnapshot::default(),
            active_tab: Tab::default(),
            popout_open: false,
            popout_tab: PopoutTab::default(),
            calendar_open: false,
            capturing_bind_id: String::new(),
            cmd_tx,
            filter_menu_open: false,
            filter_kind: None,
            filter_format: None,
            calendar: CalendarState::default(),
            open_select: None,
            key_sub: None,
        }
    }

    pub fn apply_snapshot(&mut self, mut snap: UiSnapshot) {
        if snap.prefs_revision < self.snapshot.prefs_revision {
            snap.prefs = self.snapshot.prefs.clone();
            snap.prefs_revision = self.snapshot.prefs_revision;
        }
        self.snapshot = snap;
    }

    pub fn update_preferences(&mut self, prefs: UiPreferences) {
        self.snapshot.prefs = prefs.clone();
        self.snapshot.prefs_revision = self.snapshot.prefs_revision.wrapping_add(1);
        let _ = self.cmd_tx.send(UiCommand::UpdatePreferences(prefs));
    }

    /// Abre a aba Galeria e pede dados frescos (arquivos podem ter mudado fora
    /// do app desde a última atualização).
    pub fn open_gallery(&mut self) {
        self.active_tab = Tab::Gallery;
        let _ = self.cmd_tx.send(UiCommand::RefreshGallery);
    }

    /// Fecha o dropdown de Ajustes e limpa o estado ligado a ele.
    pub fn close_popout(&mut self) {
        self.popout_open = false;
        self.open_select = None;
        self.capturing_bind_id.clear();
    }

    /// Fecha o overlay de topo (calendário, menu de filtros ou Ajustes);
    /// devolve `true` quando fechou algum.
    fn close_top_overlay(&mut self) -> bool {
        if self.calendar_open {
            self.calendar_open = false;
        } else if self.filter_menu_open {
            self.filter_menu_open = false;
        } else if self.popout_open {
            self.close_popout();
        } else {
            return false;
        }
        true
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
            .child(self.tab_button(cx, Tab::Home, "tab-home", "Home", "house"))
            .child(self.tab_button(cx, Tab::Gallery, "tab-gallery", "Galeria", "images"))
            .child(div().flex_1())
            .child(
                theme::icon_button("gear", theme::TEXT_PRIMARY)
                    .id("settings-gear")
                    .debug_selector(|| "settings-gear".to_string())
                    .role(Role::Button)
                    .aria_label("Abrir configurações")
                    .aria_expanded(self.popout_open)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.popout_open = !this.popout_open;
                        // Paridade com o Slint: abrir os ajustes recarrega os dispositivos.
                        if this.popout_open {
                            let _ = this.cmd_tx.send(UiCommand::RefreshAudioDevices);
                        } else {
                            this.close_popout();
                        }
                        cx.notify();
                    })),
            )
    }

    fn tab_button(
        &self,
        cx: &mut Context<Self>,
        tab: Tab,
        id: &'static str,
        label: &'static str,
        icon_name: &'static str,
    ) -> impl IntoElement {
        let active = self.active_tab == tab;
        let icon_color = if active {
            theme::ACCENT_HOVER
        } else {
            theme::TEXT_SECONDARY
        };
        let el = div()
            .id(id)
            .debug_selector(|| id.to_string())
            .role(Role::Tab)
            .aria_label(label)
            .aria_selected(active)
            .on_click(cx.listener(move |this, _, _, cx| {
                if tab == Tab::Gallery {
                    this.open_gallery();
                } else {
                    this.active_tab = tab;
                }
                cx.notify();
            }))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(4.))
            .bg(if active {
                theme::ACCENT_MUTED
            } else {
                theme::SURFACE
            })
            .text_color(if active {
                theme::ACCENT_HOVER
            } else {
                theme::TEXT_SECONDARY
            })
            .font_weight(if active {
                FontWeight::BOLD
            } else {
                FontWeight::MEDIUM
            });
        // Aba ativa já está destacada; hover só nas inativas.
        let el = if active {
            el
        } else {
            el.hover(|s| s.bg(theme::SURFACE_HOVER))
        };
        el.cursor_pointer()
            .child(theme::lucide(icon_name, icon_color, 16.))
            .child(label)
    }

    fn content(&self, cx: &mut Context<Self>, window_width: f32) -> AnyElement {
        match self.active_tab {
            Tab::Home => home::render_home(self, cx, window_width),
            Tab::Gallery => gallery_view::render_gallery(self, cx),
        }
    }

    fn error_banner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(9.))
            .pr(px(8.))
            .py(px(6.))
            .bg(theme::DANGER_MUTED)
            .border_l_3()
            .border_color(theme::DANGER)
            .child(theme::lucide("triangle-alert", theme::DANGER, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(12.))
                    .child(self.snapshot.error_banner.clone()),
            )
            .child(
                theme::flat_button("Fechar")
                    .id("error-dismiss")
                    .role(Role::Button)
                    .aria_label("Fechar aviso")
                    .h(px(28.))
                    .px(px(10.))
                    .text_size(px(11.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.cmd_tx.send(UiCommand::DismissError);
                        cx.notify();
                    })),
            )
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.key_sub.is_none() {
            // Observer único da app: com `capturing_bind_id` preenchido, cada
            // tecla da janela passa pela captura de atalhos (widgets.rs);
            // Escape sem captura em curso fecha um overlay por vez.
            self.key_sub = Some(cx.observe_keystrokes(|this, event, _window, cx| {
                if event.keystroke.key == "escape"
                    && this.capturing_bind_id.is_empty()
                    && (this.open_select.take().is_some() || this.close_top_overlay())
                {
                    cx.notify();
                    return;
                }
                widgets::HotkeyCapture::handle_key(this, &event.keystroke, cx);
            }));
        }
        let window_width = window.bounds().size.width.as_f32();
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
            .child(self.content(cx, window_width))
            .when(self.popout_open, |this| {
                this.child(settings::render_popout(self, cx, window_width))
            })
    }
}

/// Abre a janela do app (960×560 = 120×35 células de 8×16 px). O task devolvido precisa ser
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
            // Centralizada no monitor primário (decisão de revisão visual
            // 2026-12-20; persistência de tamanho fica para depois).
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                Size::new(px(960.), px(560.)),
                cx,
            ))),
            window_min_size: Some(Size::new(px(640.), px(420.))),
            app_id: Some("br.com.lunagg.LunaStream".into()),
            ..Default::default()
        },
        move |_window, cx| cx.new(|_| RootView::new(cmd_tx.clone())),
    )
}
