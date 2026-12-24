//! Aba Home: cards de Replay/Gravação, ações e capturas recentes.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, IntoElement, ObjectFit, ParentElement, Role,
    div, img, px,
};
use luna_stream_proto::{
    HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE, HOTKEY_TOGGLE_PAUSE_RECORD, HOTKEY_TOGGLE_RECORD,
    HOTKEY_TOGGLE_WINDOW,
};

use crate::app::RootView;
use crate::gallery::{GalleryItem, MediaKind};
use crate::keybind::format_hotkey_label;
use crate::supervisor::{UiCommand, UiSnapshot};
use crate::theme;

pub fn render_home(view: &RootView, cx: &mut Context<RootView>, window_width: f32) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(16.))
        .flex_1()
        // Conteúdo rola em janelas baixas (cards de status + recentes).
        .id("home-content-scroll")
        .overflow_y_scroll()
        .child(status_cards(view, cx))
        .child(recent_captures(view, cx, window_width))
        .into_any_element()
}

/// Regra do Slint `min((w-92)/3, 220)`: 3 cards visíveis quando cabem,
/// teto 220 e piso 120 (abaixo disso o scroll assume).
pub(crate) fn recent_card_width(window_width: f32) -> f32 {
    let available = window_width - 66.0 - 28.0;
    (available / 3.0).clamp(120.0, 220.0)
}

fn status_cards(view: &RootView, cx: &mut Context<RootView>) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(16.))
        .h(px(210.))
        .child(replay_card(view, cx))
        .child(recording_card(view, cx))
}

fn card_header(title: &'static str, icon_name: &'static str, right: Option<Div>) -> Div {
    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(theme::lucide(icon_name, theme::ACCENT, 18.))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .child(title),
                ),
        );
    if let Some(right) = right {
        // Wrapper com min_w(0): em janelas estreitas o texto encolhe em vez
        // de empurrar o header para fora da janela.
        header = header.child(div().min_w(px(0.)).overflow_hidden().child(right));
    }
    header
}

fn replay_card(view: &RootView, cx: &mut Context<RootView>) -> Div {
    let snap = &view.snapshot;
    theme::luna_card(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(10.))
            .p(px(16.))
            .child(card_header(
                "Replay",
                "rotate-ccw-clock",
                Some(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::TEXT_MUTED)
                        .child(snap.replay_buffer_label.clone()),
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(10.))
                    .child(action_button(
                        cx,
                        "home-toggle-replay",
                        if snap.replay_active { "square" } else { "play" },
                        if snap.replay_active {
                            "Parar replay"
                        } else {
                            "Iniciar replay"
                        },
                        UiCommand::ToggleReplay,
                        true,
                    ))
                    .child(save_clip_button(view, cx)),
            )
            .when(!snap.last_saved_label.is_empty(), |this| {
                this.child(
                    div()
                        .debug_selector(|| "home-last-saved".into())
                        .text_size(px(11.))
                        .text_color(theme::ACCENT_HOVER)
                        .child(snap.last_saved_label.clone()),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(theme::hotkey_chip(
                        hotkey_icon(HOTKEY_TOGGLE_CAPTURE, snap),
                        hotkey_label(snap, HOTKEY_TOGGLE_CAPTURE, &snap.prefs.capture_hotkey),
                    ))
                    .child(theme::hotkey_chip(
                        hotkey_icon(HOTKEY_SAVE_CLIP, snap),
                        hotkey_label(snap, HOTKEY_SAVE_CLIP, &snap.prefs.replay_hotkey),
                    )),
            ),
    )
    // 2px sempre nos dois cards: ligar a captura troca só a cor, sem reflow.
    .border_2()
    .border_color(if snap.replay_active {
        theme::ACCENT
    } else {
        theme::BORDER
    })
    .flex()
    .flex_col()
    // flex_1 + min_w(0) no ROOT do card: sem flex_1 o card dimensiona pelo
    // conteúdo; sem min_w(0) o taffy recusa encolher abaixo do min-content
    // (min-width: auto) e a linha de cards estoura a janela em 400px.
    .flex_1()
    .min_w(px(0.))
}

fn recording_card(view: &RootView, cx: &mut Context<RootView>) -> Div {
    let snap = &view.snapshot;
    theme::luna_card(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(10.))
            .p(px(16.))
            .child(card_header(
                "Gravação",
                "scan-square",
                snap.recording.then(|| {
                    div()
                        .debug_selector(|| "home-record-status".into())
                        // min_w(0): em janela estreita o label encolhe dentro
                        // do card em vez de estourar a janela.
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_size(px(11.))
                        .text_color(theme::TEXT_MUTED)
                        .child(snap.record_status_label.clone())
                }),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(10.))
                    .child(action_button(
                        cx,
                        "home-toggle-record",
                        if snap.recording { "square" } else { "play" },
                        if snap.recording {
                            "Parar gravação"
                        } else {
                            "Iniciar gravação"
                        },
                        UiCommand::ToggleRecord,
                        true,
                    ))
                    .when(snap.recording, |this| {
                        this.child(action_button(
                            cx,
                            "home-toggle-pause",
                            if snap.record_paused { "play" } else { "pause" },
                            if snap.record_paused {
                                "Retomar gravação"
                            } else {
                                "Pausar gravação"
                            },
                            UiCommand::TogglePauseRecord,
                            false,
                        ))
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(theme::hotkey_chip(
                        hotkey_icon(HOTKEY_TOGGLE_RECORD, snap),
                        hotkey_label(snap, HOTKEY_TOGGLE_RECORD, &snap.prefs.record_hotkey),
                    ))
                    .when(snap.recording, |this| {
                        this.child(theme::hotkey_chip(
                            hotkey_icon(HOTKEY_TOGGLE_PAUSE_RECORD, snap),
                            hotkey_label(
                                snap,
                                HOTKEY_TOGGLE_PAUSE_RECORD,
                                &snap.prefs.pause_hotkey,
                            ),
                        ))
                    }),
            ),
    )
    .border_2()
    .border_color(if snap.recording {
        theme::ACCENT
    } else {
        theme::BORDER
    })
    .flex()
    .flex_col()
    // flex_1 + min_w(0) no ROOT do card: sem flex_1 o card dimensiona pelo
    // conteúdo; sem min_w(0) o taffy recusa encolher abaixo do min-content
    // (min-width: auto) e a linha de cards estoura a janela em 400px.
    .flex_1()
    .min_w(px(0.))
}

fn action_button(
    cx: &mut Context<RootView>,
    id: &'static str,
    icon_name: &'static str,
    aria_label: &'static str,
    cmd: UiCommand,
    primary: bool,
) -> AnyElement {
    let icon_color = if primary {
        theme::ON_ACCENT
    } else {
        theme::TEXT_PRIMARY
    };
    let mut btn = theme::icon_button(icon_name, icon_color)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(aria_label);
    if primary {
        btn = btn.bg(theme::ACCENT).border_color(theme::ACCENT);
    }
    btn.on_click(cx.listener(move |this, _, _, cx| {
        let _ = this.cmd_tx.send(cmd.clone());
        cx.notify();
    }))
    .into_any_element()
}

fn save_clip_button(view: &RootView, cx: &mut Context<RootView>) -> AnyElement {
    let enabled = view.snapshot.can_save_clip && !view.snapshot.saving_clip;
    let mut btn = div()
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .bg(if enabled {
            theme::SURFACE
        } else {
            theme::SURFACE_ELEVATED
        })
        .border_1()
        .border_color(theme::BORDER)
        .rounded(px(6.))
        .id("home-save-clip")
        .debug_selector(|| "home-save-clip".into())
        .role(Role::Button)
        .aria_label(if enabled {
            "Salvar clipe"
        } else {
            "Salvar clipe indisponível"
        })
        .child(theme::lucide(
            "save",
            if enabled {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
            18.,
        ));
    if enabled {
        btn = btn
            .hover(|s| s.bg(theme::SURFACE_HOVER))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                let _ = this.cmd_tx.send(UiCommand::SaveClip);
                cx.notify();
            }));
    } else {
        btn = btn.cursor_default();
    }
    btn.into_any_element()
}

fn recent_captures(view: &RootView, cx: &mut Context<RootView>, window_width: f32) -> Div {
    let card_w = recent_card_width(window_width);
    let row_width = window_width - 66.0;
    let overflow = view.snapshot.recent_items.len() as f32 * (card_w + 14.0) - 14.0 > row_width;
    theme::luna_card(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(12.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .child("Capturas Recentes"),
                    )
                    .child(
                        theme::flat_button("Ver tudo")
                            .id("home-view-all")
                            .role(Role::Button)
                            .aria_label("Ver todas as capturas")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_gallery();
                                cx.notify();
                            })),
                    ),
            )
            .when(view.snapshot.recent_items.is_empty(), |this| {
                this.child(
                    div()
                        .debug_selector(|| "home-recent-empty".into())
                        .h(px(100.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme::SURFACE_ELEVATED)
                        .border_1()
                        .border_color(theme::BORDER)
                        .rounded(px(6.))
                        .text_size(px(12.))
                        .text_color(theme::TEXT_MUTED)
                        .child("Nenhuma captura recente encontrada em ~/Vídeos/Luna."),
                )
            })
            .when(!view.snapshot.recent_items.is_empty(), |this| {
                this.child(
                    div()
                        .relative()
                        .child(
                            div()
                                .id("home-recent-scroll")
                                .flex()
                                .flex_row()
                                .gap(px(14.))
                                .overflow_x_scroll()
                                .children(view.snapshot.recent_items.iter().enumerate().map(
                                    |(index, item)| recent_item_card(cx, index, item, card_w),
                                )),
                        )
                        // Fade à direita sinaliza mais itens que cabem; gradiente
                        // real via SVG (resvg) — gpui 0.3 não tem gradient em Div.
                        .when(overflow, |this| {
                            this.child(
                                gpui::img("icons/fade-right")
                                    .absolute()
                                    .right(px(0.))
                                    .top(px(0.))
                                    .bottom(px(0.))
                                    .w(px(28.)),
                            )
                        }),
                )
            }),
    )
    .flex()
    .flex_col()
    .flex_1()
}

fn recent_item_card(
    cx: &mut Context<RootView>,
    index: usize,
    item: &GalleryItem,
    card_w: f32,
) -> AnyElement {
    let is_clip = item.kind == MediaKind::Clip;
    let title = item.title.clone();
    let path = item.path.clone();
    div()
        .id(ElementId::named_usize("home-recent-item", index))
        .debug_selector(move || format!("home-recent-item-{index}"))
        .role(Role::Button)
        .aria_label(title.clone())
        .w(px(card_w))
        .h(px(185.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(8.))
        .bg(theme::SURFACE_ELEVATED)
        .border_1()
        .border_color(theme::BORDER)
        .rounded(px(6.))
        .hover(|s| s.bg(theme::SURFACE_HOVER))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            let _ = this.cmd_tx.send(UiCommand::OpenMedia(path.clone()));
            cx.notify();
        }))
        .child(item_thumbnail(item, is_clip))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_ellipsis()
                .line_clamp(1)
                .child(title),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_size(px(11.))
                .child(
                    div()
                        .text_color(theme::TEXT_SECONDARY)
                        .child(item.date_label.clone()),
                )
                .child(
                    div()
                        .text_color(theme::TEXT_MUTED)
                        .child(item.size_label.clone()),
                ),
        )
        .into_any_element()
}

fn item_thumbnail(item: &GalleryItem, is_clip: bool) -> Div {
    let thumb = item.thumb_path.as_deref().filter(|path| path.is_file());
    div()
        .relative()
        .flex_1()
        .bg(theme::BACKGROUND)
        .rounded(px(4.))
        .overflow_hidden()
        .when_some(thumb, |this, path| {
            this.child(
                div()
                    .debug_selector(|| "home-recent-thumb".to_string())
                    .size_full()
                    .child(
                        img(path.to_path_buf())
                            .object_fit(ObjectFit::Cover)
                            .size_full(),
                    ),
            )
        })
        .when(thumb.is_none(), |this| {
            this.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(theme::lucide("image-off", theme::TEXT_MUTED, 24.)),
            )
        })
        .child(
            div().absolute().left(px(6.)).top(px(6.)).child(
                theme::pill_badge(item.kind.label())
                    .bg(if is_clip {
                        theme::ACCENT
                    } else {
                        theme::BACKGROUND
                    })
                    .text_color(if is_clip {
                        theme::ON_ACCENT
                    } else {
                        theme::TEXT_PRIMARY
                    }),
            ),
        )
        .child(
            div()
                .absolute()
                .right(px(6.))
                .bottom(px(6.))
                .child(theme::pill_badge(item.duration_label.clone())),
        )
}

/// Ícone da ação que a hotkey vai executar AGORA (mesmo ícone do botão
/// correspondente), não um ícone fixo por bind.
pub(crate) fn hotkey_icon(bind_id: &str, snap: &UiSnapshot) -> &'static str {
    match bind_id {
        HOTKEY_SAVE_CLIP => "save",
        HOTKEY_TOGGLE_RECORD => {
            if snap.recording {
                "square"
            } else {
                "play"
            }
        }
        HOTKEY_TOGGLE_PAUSE_RECORD => {
            if snap.record_paused {
                "play"
            } else {
                "pause"
            }
        }
        HOTKEY_TOGGLE_WINDOW => "eye",
        // toggle_capture é a mesma ação do botão de replay (daemon: replay_start/stop).
        _ => {
            if snap.replay_active {
                "square"
            } else {
                "play"
            }
        }
    }
}

/// Rótulo do chip de atalho: trigger real do daemon quando bound; senão, o preferido.
pub(crate) fn hotkey_label(snap: &UiSnapshot, bind_id: &str, requested: &str) -> String {
    let trigger = snap
        .hotkeys
        .iter()
        .find(|b| b.id == bind_id && b.bound)
        .map(|b| {
            if b.trigger.is_empty() {
                requested
            } else {
                b.trigger.as_str()
            }
        })
        .unwrap_or(requested);
    format_hotkey_label(trigger)
}

#[cfg(test)]
mod tests {
    use luna_stream_proto::{
        HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE, HOTKEY_TOGGLE_PAUSE_RECORD, HOTKEY_TOGGLE_RECORD,
        HotkeyStatus,
    };

    use super::{hotkey_icon, hotkey_label, recent_card_width};
    use crate::supervisor::UiSnapshot;

    #[test]
    fn recent_card_width_follows_slint_rule() {
        // 3 cards visíveis: (w−94)/3, teto 220, piso 120.
        assert!((recent_card_width(480.0) - 128.67).abs() < 0.01);
        assert!((recent_card_width(720.0) - 208.67).abs() < 0.01);
        assert_eq!(recent_card_width(900.0), 220.0);
        assert_eq!(recent_card_width(400.0), 120.0);
    }

    fn snap_with(bind: Option<HotkeyStatus>) -> UiSnapshot {
        let mut snap = UiSnapshot::default();
        if let Some(b) = bind {
            snap.hotkeys.push(b);
        }
        snap
    }

    #[test]
    fn bound_bind_uses_daemon_trigger() {
        let snap = snap_with(Some(HotkeyStatus {
            id: HOTKEY_SAVE_CLIP.into(),
            trigger: "ALT+F8".into(),
            bound: true,
        }));
        assert_eq!(hotkey_label(&snap, HOTKEY_SAVE_CLIP, "ALT+F5"), "Alt + F8");
    }

    #[test]
    fn unbound_bind_falls_back_to_requested() {
        let snap = snap_with(Some(HotkeyStatus {
            id: HOTKEY_SAVE_CLIP.into(),
            trigger: "ALT+F8".into(),
            bound: false,
        }));
        assert_eq!(hotkey_label(&snap, HOTKEY_SAVE_CLIP, "ALT+F5"), "Alt + F5");
    }

    #[test]
    fn missing_bind_falls_back_to_requested() {
        let snap = snap_with(None);
        assert_eq!(hotkey_label(&snap, HOTKEY_SAVE_CLIP, "ALT+F5"), "Alt + F5");
    }

    #[test]
    fn hotkey_icon_matches_next_action() {
        let snap = UiSnapshot::default();
        assert_eq!(hotkey_icon(HOTKEY_TOGGLE_CAPTURE, &snap), "play");
        assert_eq!(hotkey_icon(HOTKEY_TOGGLE_RECORD, &snap), "play");
        assert_eq!(hotkey_icon(HOTKEY_TOGGLE_PAUSE_RECORD, &snap), "pause");
        assert_eq!(hotkey_icon(HOTKEY_SAVE_CLIP, &snap), "save");

        let mut snap = snap;
        snap.replay_active = true;
        snap.recording = true;
        snap.record_paused = true;
        assert_eq!(hotkey_icon(HOTKEY_TOGGLE_CAPTURE, &snap), "square");
        assert_eq!(hotkey_icon(HOTKEY_TOGGLE_RECORD, &snap), "square");
        assert_eq!(hotkey_icon(HOTKEY_TOGGLE_PAUSE_RECORD, &snap), "play");
    }
}
