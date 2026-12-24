//! Ajustes: dropdown ancorado na engrenagem com abas internas (Geral, Vídeo,
//! Áudio, Atalhos); "Sistema & Sobre" vive na aba Geral.
//!
//! Toda mudança em um controle monta o `UiPreferences` completo a partir de
//! `snapshot.prefs` e emite `UpdatePreferences` — a ligação com a HUD overlay
//! já existe no host; a UI não toca o overlay diretamente.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, IntoElement, ParentElement, Role,
    SharedString, div, px,
};
use luna_stream_overlay::{OverlayAnimationStyle, OverlaySpeed, OverlayTextSize};
use luna_stream_proto::{
    AudioDeviceEntry, ContainerFormat, HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE,
    HOTKEY_TOGGLE_PAUSE_RECORD, HOTKEY_TOGGLE_RECORD, HOTKEY_TOGGLE_WINDOW, NoiseSuppression,
};

use crate::app::{PopoutTab, RootView};
use crate::config::{
    AUDIO_DEVICE_DEFAULT, AUDIO_DEVICE_OFF, AudioCaptureProfile, ResolutionPreset, UiPreferences,
};
use crate::supervisor::UiCommand;
use crate::theme;
use crate::widgets::{HotkeyCapture, Select, SelectOption, Stepper, Switch};

const GITHUB_URL: &str = "https://github.com/guigumi/luna-stream";

/// Dropdown de Ajustes: popover ancorado abaixo da engrenagem, com abas
/// internas Geral/Vídeo/Áudio/Atalhos. Fecha com clique-fora, no X ou Escape.
pub fn render_popout(view: &RootView, cx: &mut Context<RootView>, window_width: f32) -> AnyElement {
    let card_w = (window_width - 24.0).clamp(200.0, 400.0);
    let locked = session_locked(view);
    let video_content = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .when(locked, |this| this.child(session_lock_banner()))
        .child(buffer_rows(view, cx, "popout"))
        .child(video_rows(view, cx, "popout"));

    div()
        .absolute()
        .size_full()
        .child(
            // Backdrop da janela inteira: `occlude()` no card (inserido depois,
            // logo na frente) faz o hit test do gpui parar nele, então o clique
            // interno não vaza para cá; sem o backdrop os bordos da janela
            // deixariam o clique atravessar para a home/galeria atrás.
            div()
                .id("settings-popout-backdrop")
                .debug_selector(|| "settings-popout-backdrop".into())
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_popout();
                    cx.notify();
                })),
        )
        .child(
            div()
                .absolute()
                .debug_selector(|| "settings-popout-card".into())
                .occlude()
                .top(px(56.))
                .right(px(12.))
                .bottom(px(12.))
                // Dropdown ancorado sob a engrenagem; encolhe até a borda
                // esquerda da janela em janelas estreitas.
                .w(px(card_w))
                .flex()
                .flex_col()
                .bg(theme::SURFACE)
                .border_1()
                .border_color(theme::BORDER)
                .rounded(px(6.))
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(16.))
                        .h(px(44.))
                        .bg(theme::SURFACE_ELEVATED)
                        .border_b_1()
                        .border_color(theme::BORDER)
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::BOLD)
                                .child("Configurações"),
                        )
                        .child(
                            div()
                                .id("settings-popout-close")
                                .debug_selector(|| "settings-popout-close".to_string())
                                .role(Role::Button)
                                .aria_label("Fechar configurações")
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .hover(|s| s.bg(theme::SURFACE_HOVER))
                                .cursor_pointer()
                                .child(theme::lucide("close", theme::TEXT_SECONDARY, 16.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_popout();
                                    cx.notify();
                                })),
                        ),
                )
                .child(popout_tab_bar(view.popout_tab, cx))
                .child(
                    div()
                        .id("settings-popout-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .p(px(12.))
                        .child(match view.popout_tab {
                            PopoutTab::Geral => popout_panel(
                                "settings-panel-geral",
                                system_rows(view, cx, "popout"),
                            ),
                            PopoutTab::Video => popout_panel("settings-panel-video", video_content),
                            PopoutTab::Audio => popout_panel(
                                "settings-panel-audio",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.))
                                    .when(locked, |this| this.child(session_lock_banner()))
                                    .child(audio_rows(view, cx, "popout")),
                            ),
                            PopoutTab::Atalhos => popout_panel(
                                "settings-panel-hotkeys",
                                hotkeys_rows(view, cx, "popout"),
                            ),
                        }),
                ),
        )
        .into_any_element()
}

fn session_locked(view: &RootView) -> bool {
    view.snapshot.recording || view.snapshot.replay_active
}

fn session_lock_banner() -> Div {
    div()
        .debug_selector(|| "settings-lock-banner".to_string())
        .px(px(10.))
        .py(px(8.))
        .bg(theme::ACCENT_MUTED)
        .border_1()
        .border_color(theme::ACCENT)
        .rounded(px(4.))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::ACCENT_HOVER)
        .child("Pare a gravação ou o replay para alterar.")
}

fn popout_panel(selector: &'static str, content: Div) -> Div {
    div()
        .debug_selector(move || selector.to_string())
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(content)
}

fn popout_tab_bar(active: PopoutTab, cx: &mut Context<RootView>) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(4.))
        .px(px(12.))
        .pt(px(8.))
        // Faixa elevada + divisor: separa as abas do conteúdo rolado.
        .bg(theme::SURFACE_ELEVATED)
        .border_b_1()
        .border_color(theme::BORDER)
        .child(popout_tab_button(
            cx,
            PopoutTab::Geral,
            "geral",
            "Geral",
            active == PopoutTab::Geral,
        ))
        .child(popout_tab_button(
            cx,
            PopoutTab::Video,
            "video",
            "Vídeo",
            active == PopoutTab::Video,
        ))
        .child(popout_tab_button(
            cx,
            PopoutTab::Audio,
            "audio",
            "Áudio",
            active == PopoutTab::Audio,
        ))
        .child(popout_tab_button(
            cx,
            PopoutTab::Atalhos,
            "atalhos",
            "Atalhos",
            active == PopoutTab::Atalhos,
        ))
}

fn popout_tab_button(
    cx: &mut Context<RootView>,
    tab: PopoutTab,
    suffix: &'static str,
    label: &'static str,
    active: bool,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "popout-tab-{suffix}"
        ))))
        .debug_selector(move || format!("popout-tab-{suffix}"))
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(active)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.popout_tab = tab;
            cx.notify();
        }))
        .px(px(10.))
        .py(px(6.))
        .text_size(px(12.))
        .font_weight(if active {
            FontWeight::BOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            theme::ACCENT
        } else {
            theme::TEXT_SECONDARY
        })
        // Indicador: subrayado accent na aba ativa (borda transparente nas
        // inativas mantém a altura estável).
        .border_b_2()
        .border_color(if active {
            theme::ACCENT
        } else {
            gpui::transparent_black()
        })
        .child(label)
}

fn setting_row(title: &'static str, description: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_1()
                // min_w 0 deixa a coluna encolher abaixo do min-content do
                // texto; sem isso a linha estoura a largura da janela.
                .min_w(px(0.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!description.is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::TEXT_SECONDARY)
                            .child(description),
                    )
                }),
        )
        .child(control)
}

fn section_separator(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(10.))
        .border_t_1()
        .border_color(theme::BORDER)
        .child(
            div()
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .text_color(theme::TEXT_MUTED)
                .child(title),
        )
}

fn buffer_rows(view: &RootView, cx: &mut Context<RootView>, prefix: &str) -> Div {
    let prefs = &view.snapshot.prefs;
    let locked = session_locked(view);
    let max_secs = cap_or(view.snapshot.caps.max_replay_secs, 600);
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(setting_row(
            "Duração do Buffer de Replay",
            "Janela contínua de memória para gravação retroativa.",
            Stepper {
                id: format!("{prefix}-replay-duration"),
                value: prefs.replay_duration_secs,
                min: 5,
                max: max_secs,
                step: 5,
                unit: "s",
                disabled: locked,
            }
            .render(cx, |p, value| p.replay_duration_secs = value),
        ))
        .child(
            div()
                .text_size(px(11.))
                .text_color(theme::TEXT_SECONDARY)
                .child(format!(
                    "Consumo estimado: {} MB de RAM.",
                    prefs.estimated_buffer_ram_mb()
                )),
        )
}

fn video_rows(view: &RootView, cx: &mut Context<RootView>, prefix: &str) -> Div {
    let prefs = &view.snapshot.prefs;
    let locked = session_locked(view);
    let caps = &view.snapshot.caps;
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(section_separator("CODIFICAÇÃO"))
        .child(setting_row(
            "Taxa de Bits (Bitrate)",
            "Qualidade da imagem em Kbps.",
            Stepper {
                id: format!("{prefix}-bitrate"),
                value: prefs.bitrate_kbps,
                min: cap_or(caps.min_bitrate_kbps, 1_000),
                max: cap_or(caps.max_bitrate_kbps, 100_000),
                step: 1_000,
                unit: "Kbps",
                disabled: locked,
            }
            .render(cx, |p, value| p.bitrate_kbps = value),
        ))
        .child(setting_row(
            "Taxa de Quadros (FPS)",
            "Quadros por segundo da captura.",
            Stepper {
                id: format!("{prefix}-fps"),
                value: prefs.fps,
                min: cap_or(caps.min_fps, 15),
                max: cap_or(caps.max_fps, 240),
                step: 15,
                unit: "fps",
                disabled: locked,
            }
            .render(cx, |p, value| p.fps = value),
        ))
        .child(setting_row(
            "Resolução",
            "Dimensão de renderização do codificador.",
            Select {
                id: format!("{prefix}-resolution"),
                aria: "Resolução",
                selected: resolution_index(prefs.resolution),
                options: resolution_options(),
                disabled: locked,
            }
            .render(view, cx, |p, value| {
                p.resolution = match value.as_str() {
                    "p1440" => ResolutionPreset::P1440,
                    "p1080" => ResolutionPreset::P1080,
                    "p720" => ResolutionPreset::P720,
                    _ => ResolutionPreset::Native,
                };
            }),
        ))
        .child(section_separator("ARQUIVO"))
        .child(setting_row(
            "Formato de Arquivo",
            "MP4 (máxima compatibilidade) ou MKV (tolerante a quedas).",
            div()
                .flex()
                .flex_row()
                .gap(px(6.))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-format-mp4"),
                    "MP4",
                    prefs.format == ContainerFormat::Mp4,
                    locked,
                    |p| p.format = ContainerFormat::Mp4,
                ))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-format-mkv"),
                    "MKV",
                    prefs.format == ContainerFormat::Mkv,
                    locked,
                    |p| p.format = ContainerFormat::Mkv,
                )),
        ))
}

fn audio_rows(view: &RootView, cx: &mut Context<RootView>, prefix: &str) -> Div {
    let prefs = &view.snapshot.prefs;
    let locked = session_locked(view);
    let game_only = prefs.audio_profile == AudioCaptureProfile::GameOnly;
    let output_options = with_missing_device(
        output_options(&view.snapshot.audio_outputs),
        &prefs.output_device,
    );
    let mic_options =
        with_missing_device(mic_options(&view.snapshot.audio_inputs), &prefs.mic_device);

    let mut rows = div().flex().flex_col().gap(px(12.)).child(setting_row(
        "Modo de Gravação de Áudio",
        if game_only {
            "Somente jogo: áudio do jogo isolado via PipeWire (sem mic, sem voz)."
        } else {
            "Áudio do sistema: mistura jogo, voz, saída geral e microfone."
        },
        div()
            .flex()
            .flex_row()
            .gap(px(6.))
            .child(pref_chip(
                cx,
                format!("{prefix}-audio-profile-game"),
                "Somente jogo",
                game_only,
                locked,
                |p| p.audio_profile = AudioCaptureProfile::GameOnly,
            ))
            .child(pref_chip(
                cx,
                format!("{prefix}-audio-profile-system"),
                "Áudio do sistema",
                !game_only,
                locked,
                |p| p.audio_profile = AudioCaptureProfile::SystemAndMic,
            )),
    ));

    if !game_only {
        rows = rows
            .child(section_separator("MICROFONE E DISPOSITIVOS"))
            .child(setting_row(
                "Supressão de Ruído (microfone)",
                noise_description(prefs.noise_suppression),
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(pref_chip(
                        cx,
                        format!("{prefix}-noise-off"),
                        "Desligada",
                        prefs.noise_suppression == NoiseSuppression::Off,
                        locked,
                        |p| p.noise_suppression = NoiseSuppression::Off,
                    ))
                    .child(pref_chip(
                        cx,
                        format!("{prefix}-noise-light"),
                        "Leve",
                        prefs.noise_suppression == NoiseSuppression::Light,
                        locked,
                        |p| p.noise_suppression = NoiseSuppression::Light,
                    ))
                    .child(pref_chip(
                        cx,
                        format!("{prefix}-noise-good"),
                        "Boa",
                        prefs.noise_suppression == NoiseSuppression::Good,
                        locked,
                        |p| p.noise_suppression = NoiseSuppression::Good,
                    )),
            ))
            .child(setting_row(
                "Dispositivo de Saída (Fone / Alto-falante)",
                "",
                Select {
                    id: format!("{prefix}-output-device"),
                    aria: "Dispositivo de saída",
                    selected: device_index(&output_options, &prefs.output_device),
                    options: output_options,
                    disabled: locked,
                }
                .render(view, cx, |p, value| p.output_device = value),
            ))
            .child(setting_row(
                "Dispositivo de Microfone",
                "Incluir voz do microfone nas capturas e replays.",
                Select {
                    id: format!("{prefix}-mic-device"),
                    aria: "Dispositivo de microfone",
                    selected: device_index(&mic_options, &prefs.mic_device),
                    options: mic_options,
                    disabled: locked,
                }
                .render(view, cx, |p, value| p.mic_device = value),
            ));
    }
    rows
}

fn hotkeys_rows(view: &RootView, cx: &mut Context<RootView>, prefix: &str) -> Div {
    let prefs = &view.snapshot.prefs;
    let reset_id = format!("{prefix}-reset-hotkeys");
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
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
                        .child("Atalhos Globais (Binds)"),
                )
                .child(
                    theme::flat_button("Restaurar Padrões")
                        .id(ElementId::Name(SharedString::from(reset_id.clone())))
                        .debug_selector(move || reset_id)
                        .role(Role::Button)
                        .aria_label("Restaurar atalhos padrão")
                        .h(px(28.))
                        .text_size(px(11.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.cmd_tx.send(UiCommand::ResetDefaultHotkeys);
                            cx.notify();
                        })),
                ),
        )
        .child(HotkeyCapture::row(
            view,
            cx,
            prefix,
            HOTKEY_TOGGLE_CAPTURE,
            "Iniciar / Parar Captura (Replay)",
            "Liga ou desliga o buffer de replay.",
        ))
        .child(HotkeyCapture::row(
            view,
            cx,
            prefix,
            HOTKEY_SAVE_CLIP,
            "Salvar Clipe",
            "Grava os últimos segundos do buffer em arquivo de vídeo.",
        ))
        .child(HotkeyCapture::row(
            view,
            cx,
            prefix,
            HOTKEY_TOGGLE_RECORD,
            "Iniciar / Parar Gravação",
            "Alterna a gravação contínua do vídeo e áudio.",
        ))
        .child(HotkeyCapture::row(
            view,
            cx,
            prefix,
            HOTKEY_TOGGLE_PAUSE_RECORD,
            "Pausar / Retomar Gravação",
            "Congela e destrava o tempo da gravação contínua.",
        ))
        .child(HotkeyCapture::row(
            view,
            cx,
            prefix,
            HOTKEY_TOGGLE_WINDOW,
            "Mostrar / Ocultar Janela",
            "Alterna entre exibir a janela e escondê-la na bandeja.",
        ))
        .child(setting_row(
            "Duração do Clipe (segundos)",
            "Tempo salvo pela bind de clipe; limitado ao que o buffer tiver.",
            Stepper {
                id: format!("{prefix}-clip-duration"),
                value: prefs.clip_duration_secs,
                min: 5,
                max: 1_800,
                step: 5,
                unit: "s",
                disabled: false,
            }
            .render(cx, |p, value| p.clip_duration_secs = value),
        ))
}

fn system_rows(view: &RootView, cx: &mut Context<RootView>, prefix: &str) -> Div {
    let prefs = &view.snapshot.prefs;
    let appearance = prefs.overlay_appearance;
    // Status do motor vive aqui (Geral); a home não mostra rodapé de conexão —
    // desconexão chega à UI pelo banner overlay de erro do supervisor.
    let encoder = view.snapshot.encoder_label.trim();
    let (status_text, status_color) = if view.snapshot.daemon_connected {
        (
            if encoder.is_empty() {
                "Conectado".to_string()
            } else {
                format!("Conectado · {encoder}")
            },
            theme::TEXT_MUTED,
        )
    } else {
        ("Desconectado".to_string(), theme::DANGER)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Status do sistema"),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme::TEXT_MUTED)
                                .child("Estado atual do motor de gravação."),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "settings-system-status".to_string())
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(status_color)
                        .child(status_text),
                ),
        )
        .child(setting_row(
            "Limpar buffer após salvar clipe",
            "Reinicia a janela de gravação para não duplicar cenas.",
            Switch {
                id: format!("{prefix}-clear-after-save"),
                aria: "Limpar buffer após salvar clipe",
                on: prefs.clear_after_save,
                on_text: "Ativado",
                off_text: "Desativado",
            }
            .render(cx, |p| p.clear_after_save = !p.clear_after_save),
        ))
        .child(setting_row(
            "Iniciar minimizado na bandeja",
            "Oculta a interface gráfica na inicialização mantendo o serviço ativo.",
            Switch {
                id: format!("{prefix}-start-minimized"),
                aria: "Iniciar minimizado na bandeja",
                on: prefs.start_minimized,
                on_text: "Ativado",
                off_text: "Desativado",
            }
            .render(cx, |p| p.start_minimized = !p.start_minimized),
        ))
        .child(section_separator("HUD IN-GAME"))
        .child(setting_row(
            "Exibir HUD in-game",
            "Avisos rápidos sobre jogos ao salvar clipes ou gravar.",
            Switch {
                id: format!("{prefix}-overlay-enabled"),
                aria: "Exibir HUD in-game",
                on: prefs.overlay_enabled,
                on_text: "Ativada",
                off_text: "Desativada",
            }
            .render(cx, |p| p.overlay_enabled = !p.overlay_enabled),
        ))
        .child(setting_row(
            "Duração",
            "Tempo que o cartão permanece visível.",
            div()
                .flex()
                .flex_row()
                .gap(px(6.))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-overlay-speed-fast"),
                    "Rápida 1,5s",
                    appearance.speed == OverlaySpeed::Fast,
                    false,
                    |p| p.overlay_appearance.speed = OverlaySpeed::Fast,
                ))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-overlay-speed-normal"),
                    "Normal 2,5s",
                    appearance.speed == OverlaySpeed::Normal,
                    false,
                    |p| p.overlay_appearance.speed = OverlaySpeed::Normal,
                ))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-overlay-speed-slow"),
                    "Lenta 4s",
                    appearance.speed == OverlaySpeed::Slow,
                    false,
                    |p| p.overlay_appearance.speed = OverlaySpeed::Slow,
                )),
        ))
        .child(setting_row(
            "Tamanho do texto",
            "Título e subtítulo da HUD.",
            div()
                .flex()
                .flex_row()
                .gap(px(6.))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-overlay-text-small"),
                    "Pequeno",
                    appearance.text_size == OverlayTextSize::Small,
                    false,
                    |p| p.overlay_appearance.text_size = OverlayTextSize::Small,
                ))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-overlay-text-normal"),
                    "Normal",
                    appearance.text_size == OverlayTextSize::Normal,
                    false,
                    |p| p.overlay_appearance.text_size = OverlayTextSize::Normal,
                ))
                .child(pref_chip(
                    cx,
                    format!("{prefix}-overlay-text-large"),
                    "Grande",
                    appearance.text_size == OverlayTextSize::Large,
                    false,
                    |p| p.overlay_appearance.text_size = OverlayTextSize::Large,
                )),
        ))
        .child(setting_row(
            "Animação",
            "Entrada e saída suave do cartão.",
            Switch {
                id: format!("{prefix}-overlay-animation"),
                aria: "Animação da HUD",
                on: appearance.animation_enabled,
                on_text: "Ativada",
                off_text: "Desativada",
            }
            .render(cx, |p| {
                p.overlay_appearance.animation_enabled = !p.overlay_appearance.animation_enabled
            }),
        ))
        .when(appearance.animation_enabled, |this| {
            this.child(setting_row(
                "Estilo da animação",
                "Como o cartão aparece e desaparece.",
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(pref_chip(
                        cx,
                        format!("{prefix}-overlay-anim-slide"),
                        "Deslizar",
                        appearance.animation_style == OverlayAnimationStyle::Slide,
                        false,
                        |p| p.overlay_appearance.animation_style = OverlayAnimationStyle::Slide,
                    ))
                    .child(pref_chip(
                        cx,
                        format!("{prefix}-overlay-anim-fade"),
                        "Fade",
                        appearance.animation_style == OverlayAnimationStyle::Fade,
                        false,
                        |p| p.overlay_appearance.animation_style = OverlayAnimationStyle::Fade,
                    )),
            ))
        })
        .child(about_row(view, prefix))
}

fn about_row(view: &RootView, prefix: &str) -> Div {
    let github_id = format!("{prefix}-github-link");
    let cmd_tx = view.cmd_tx.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .pt(px(4.))
        .child(
            div()
                .id(ElementId::Name(SharedString::from(github_id.clone())))
                .debug_selector(move || github_id)
                .role(Role::Button)
                .aria_label("Abrir GitHub do projeto")
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::TEXT_SECONDARY)
                .hover(|s| s.text_color(theme::ACCENT_HOVER))
                .cursor_pointer()
                .child("GitHub")
                .on_click(move |_event, _window, _cx| {
                    if std::process::Command::new("xdg-open")
                        .arg(GITHUB_URL)
                        .spawn()
                        .is_err()
                    {
                        let _ = cmd_tx.send(UiCommand::UiError(
                            "Não foi possível abrir o link do GitHub.".to_string(),
                        ));
                    }
                }),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(theme::TEXT_MUTED)
                .child(format!("Luna Stream v{}", env!("CARGO_PKG_VERSION"))),
        )
}

fn pref_chip(
    cx: &mut Context<RootView>,
    id: String,
    label: &'static str,
    active: bool,
    disabled: bool,
    apply: impl Fn(&mut UiPreferences) + 'static,
) -> AnyElement {
    let mut chip = theme::flat_filter_chip(label, active, disabled)
        .id(ElementId::Name(SharedString::from(id.clone())))
        .debug_selector(move || id)
        .role(Role::Button)
        .aria_label(label);
    if !disabled {
        chip = chip.on_click(cx.listener(move |this, _, _, cx| {
            let mut prefs = this.snapshot.prefs.clone();
            apply(&mut prefs);
            this.snapshot.prefs = prefs.clone();
            let _ = this.cmd_tx.send(UiCommand::UpdatePreferences(prefs));
            cx.notify();
        }));
    }
    chip.into_any_element()
}

// Capacidades chegam zero até o daemon conectar; usa os padrões do Slint.
fn cap_or(value: u32, fallback: u32) -> u32 {
    if value == 0 { fallback } else { value }
}

fn noise_description(suppression: NoiseSuppression) -> &'static str {
    match suppression {
        NoiseSuppression::Good => {
            "RNNoise: melhor qualidade; sem o plugin de sistema usa webrtcdsp forte."
        }
        NoiseSuppression::Light => "webrtcdsp: toque leve, sem dependências extras.",
        NoiseSuppression::Off => "Sem supressão de ruído.",
    }
}

fn resolution_options() -> Vec<SelectOption> {
    [
        ResolutionPreset::Native,
        ResolutionPreset::P1440,
        ResolutionPreset::P1080,
        ResolutionPreset::P720,
    ]
    .into_iter()
    .map(|preset| SelectOption {
        label: preset.label().to_string(),
        value: match preset {
            ResolutionPreset::Native => "native",
            ResolutionPreset::P1440 => "p1440",
            ResolutionPreset::P1080 => "p1080",
            ResolutionPreset::P720 => "p720",
        }
        .to_string(),
    })
    .collect()
}

fn resolution_index(preset: ResolutionPreset) -> usize {
    match preset {
        ResolutionPreset::Native => 0,
        ResolutionPreset::P1440 => 1,
        ResolutionPreset::P1080 => 2,
        ResolutionPreset::P720 => 3,
    }
}

fn output_options(devices: &[AudioDeviceEntry]) -> Vec<SelectOption> {
    let mut options = vec![SelectOption {
        label: "Padrão do Sistema".to_string(),
        value: AUDIO_DEVICE_DEFAULT.to_string(),
    }];
    options.extend(devices.iter().map(|device| SelectOption {
        label: device.label.clone(),
        value: device.id.clone(),
    }));
    options
}

fn mic_options(devices: &[AudioDeviceEntry]) -> Vec<SelectOption> {
    let mut options = output_options(devices);
    options.push(SelectOption {
        label: "Desativar microfone".to_string(),
        value: AUDIO_DEVICE_OFF.to_string(),
    });
    options
}

/// Quando o dispositivo salvo não está mais na lista, oferece a opção real em
/// vez de cair no primeiro item (que pareceria a escolha atual do usuário).
fn with_missing_device(options: Vec<SelectOption>, current: &str) -> Vec<SelectOption> {
    if current.is_empty() || options.iter().any(|option| option.value == current) {
        return options;
    }
    let mut options = options;
    options.push(SelectOption {
        label: "Dispositivo não encontrado".to_string(),
        value: current.to_string(),
    });
    options
}

fn device_index(options: &[SelectOption], current: &str) -> usize {
    options
        .iter()
        .position(|option| option.value == current)
        .unwrap_or(0)
}
