use gpui::{Point, Size, TestAppContext, VisualTestContext, prelude::*, px};
use luna_stream_proto::AudioDeviceEntry;
use luna_stream_ui::app::RootView;
use luna_stream_ui::supervisor::{UiCommand, UiSnapshot};
use tokio::sync::mpsc;

async fn open_root(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<RootView>,
    mpsc::UnboundedReceiver<UiCommand>,
) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<UiCommand>();
    let window = cx
        .update(move |cx| {
            cx.open_window(Default::default(), move |_, cx| {
                cx.new(|_| RootView::new(cmd_tx.clone()))
            })
        })
        .await
        .unwrap();
    (window, cmd_rx)
}

/// Abre o dropdown de Ajustes pela engrenagem com janela alta o bastante para
/// todo o conteúdo ficar visível sem rolagem (cliques exigem hit test real).
async fn open_popout(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<RootView>,
    mpsc::UnboundedReceiver<UiCommand>,
    VisualTestContext,
) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.simulate_window_resize(*window, Size::new(px(480.), px(3000.)));
    vcx.run_until_parked();
    click(&mut vcx, "settings-gear");
    vcx.run_until_parked();
    // Abrir o dropdown emite RefreshAudioDevices; consome para os testes
    // enxergarem só os comandos dos controles.
    let _ = cmd_rx.try_recv();
    (window, cmd_rx, vcx)
}

/// Troca a aba interna do dropdown (geral|video|audio|atalhos).
fn switch_tab(vcx: &mut VisualTestContext, suffix: &'static str) {
    click(
        vcx,
        match suffix {
            "geral" => "popout-tab-geral",
            "video" => "popout-tab-video",
            "audio" => "popout-tab-audio",
            _ => "popout-tab-atalhos",
        },
    );
    vcx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("elemento '{selector}' não renderizado"));
    let center: Point<gpui::Pixels> = bounds.center();
    cx.simulate_click(center, gpui::Modifiers::none());
}

fn audio_snapshot() -> UiSnapshot {
    UiSnapshot {
        audio_inputs: vec![
            AudioDeviceEntry {
                id: "mic-a".into(),
                label: "Mic A".into(),
            },
            AudioDeviceEntry {
                id: "mic-b".into(),
                label: "Mic B".into(),
            },
        ],
        audio_outputs: vec![AudioDeviceEntry {
            id: "out-1".into(),
            label: "Fone".into(),
        }],
        ..Default::default()
    }
}

fn apply(window: &gpui::WindowHandle<RootView>, vcx: &mut VisualTestContext, snap: UiSnapshot) {
    window
        .update(vcx, |view, _, cx| {
            view.apply_snapshot(snap);
            cx.notify();
        })
        .unwrap();
    vcx.run_until_parked();
}

// 1. Toggle de switch emite UpdatePreferences com o valor trocado (aba Geral).
#[gpui::test]
async fn switch_toggle_emits_update_preferences_with_flipped_value(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    assert!(vcx.debug_bounds("popout-clear-after-save").is_some());

    click(&mut vcx, "popout-clear-after-save");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert!(prefs.clear_after_save),
        other => panic!("comando inesperado: {other:?}"),
    }

    // O host ecoa o snapshot atualizado; o switch passa a ler o valor novo.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            prefs_revision: 1,
            prefs: luna_stream_ui::config::UiPreferences {
                clear_after_save: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    click(&mut vcx, "popout-clear-after-save");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert!(!prefs.clear_after_save),
        other => panic!("comando inesperado: {other:?}"),
    }
}

#[gpui::test]
async fn rapid_preference_changes_preserve_each_other(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;

    click(&mut vcx, "popout-clear-after-save");
    let Ok(UiCommand::UpdatePreferences(first)) = cmd_rx.try_recv() else {
        panic!("primeira mudança não emitiu UpdatePreferences");
    };
    assert!(first.clear_after_save);

    apply(&window, &mut vcx, UiSnapshot::default());

    click(&mut vcx, "popout-start-minimized");
    let Ok(UiCommand::UpdatePreferences(second)) = cmd_rx.try_recv() else {
        panic!("segunda mudança não emitiu UpdatePreferences");
    };
    assert!(
        second.clear_after_save && second.start_minimized,
        "mudanças rápidas não devem apagar a preferência anterior"
    );
}

// 2. Seleção de dispositivo de áudio emite preferência com o device escolhido
//    (aba Áudio). Porta do antigo `audio_device_selectors_populate_labels_and_mic_off_option`.
#[gpui::test]
async fn audio_device_select_emits_chosen_device(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    apply(&window, &mut vcx, audio_snapshot());
    switch_tab(&mut vcx, "audio");

    // Mic: Padrão + 2 dispositivos + Desativar.
    click(&mut vcx, "popout-mic-device");
    assert!(vcx.debug_bounds("popout-mic-device-opt-0").is_some());
    assert!(vcx.debug_bounds("popout-mic-device-opt-1").is_some());
    assert!(vcx.debug_bounds("popout-mic-device-opt-2").is_some());
    assert!(vcx.debug_bounds("popout-mic-device-opt-3").is_some());

    click(&mut vcx, "popout-mic-device-opt-2");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert_eq!(prefs.mic_device, "mic-b"),
        other => panic!("comando inesperado: {other:?}"),
    }

    // Selecionar fecha a lista; reabrir para escolher "Desativar microfone".
    click(&mut vcx, "popout-mic-device");
    click(&mut vcx, "popout-mic-device-opt-3");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert_eq!(prefs.mic_device, "off"),
        other => panic!("comando inesperado: {other:?}"),
    }

    // Saída: rótulo do dispositivo presente e seleção envia o id.
    click(&mut vcx, "popout-output-device");
    click(&mut vcx, "popout-output-device-opt-1");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert_eq!(prefs.output_device, "out-1"),
        other => panic!("comando inesperado: {other:?}"),
    }
}

// 3. Captura: tecla capturada emite CaptureHotkey{bind_id, trigger} e limpa
//    capturing_bind_id (aba Atalhos).
#[gpui::test]
async fn captured_key_emits_capture_hotkey_and_clears(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "atalhos");

    click(&mut vcx, "popout-hotkey-alter-save_clip");
    window
        .read_with(&vcx, |view, _| {
            assert_eq!(view.capturing_bind_id, "save_clip")
        })
        .unwrap();

    vcx.simulate_keystrokes("alt-f5");
    match cmd_rx.try_recv() {
        Ok(UiCommand::CaptureHotkey { bind_id, trigger }) => {
            assert_eq!(bind_id, "save_clip");
            assert_eq!(trigger, "ALT+F5");
        }
        other => panic!("comando inesperado: {other:?}"),
    }
    window
        .read_with(&vcx, |view, _| assert!(view.capturing_bind_id.is_empty()))
        .unwrap();
}

// 4. Escape limpa a captura sem emitir comando (captura tem precedência).
#[gpui::test]
async fn escape_clears_capture_without_command(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "atalhos");
    click(&mut vcx, "popout-hotkey-alter-toggle_capture");
    window
        .read_with(&vcx, |view, _| {
            assert_eq!(view.capturing_bind_id, "toggle_capture")
        })
        .unwrap();

    vcx.simulate_keystrokes("escape");
    assert!(cmd_rx.try_recv().is_err());
    window
        .read_with(&vcx, |view, _| {
            assert!(view.capturing_bind_id.is_empty());
            // Sem captura pendente, Escape não fecha o dropdown no mesmo evento.
            assert!(view.popout_open);
        })
        .unwrap();
}

// 5. Modificador sozinho não emite nada e mantém a captura aberta.
#[gpui::test]
async fn modifier_only_keeps_capture_and_emits_nothing(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "atalhos");
    click(&mut vcx, "popout-hotkey-alter-toggle_record");
    window
        .read_with(&vcx, |view, _| {
            assert_eq!(view.capturing_bind_id, "toggle_record")
        })
        .unwrap();

    vcx.simulate_keystrokes("shift");
    assert!(cmd_rx.try_recv().is_err());
    window
        .read_with(&vcx, |view, _| {
            assert_eq!(view.capturing_bind_id, "toggle_record")
        })
        .unwrap();
}

// 6. Dropdown abre com a engrenagem (refresh de dispositivos), mostra a aba
//    Geral por padrão, troca de painel pelas abas internas e fecha pelo X.
#[gpui::test]
async fn popout_opens_with_gear_tabs_and_closes(cx: &mut TestAppContext) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    click(&mut vcx, "settings-gear");
    vcx.run_until_parked();
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::RefreshAudioDevices)
    ));
    window
        .read_with(&vcx, |view, _| assert!(view.popout_open))
        .unwrap();

    // Geral visível por padrão; as outras abas trocam o painel.
    assert!(vcx.debug_bounds("settings-panel-geral").is_some());
    assert!(vcx.debug_bounds("settings-panel-video").is_none());
    for (tab, panel) in [
        ("popout-tab-video", "settings-panel-video"),
        ("popout-tab-audio", "settings-panel-audio"),
        ("popout-tab-atalhos", "settings-panel-hotkeys"),
        ("popout-tab-geral", "settings-panel-geral"),
    ] {
        click(&mut vcx, tab);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds(panel).is_some(), "aba {tab} sem {panel}");
        assert!(
            vcx.debug_bounds("settings-panel-geral").is_some() == (panel == "settings-panel-geral")
        );
    }

    // Captura iniciada não sobrevive ao fechamento do dropdown.
    window
        .update(&mut vcx, |view, _, _| {
            view.capturing_bind_id = "save_clip".to_string();
        })
        .unwrap();

    click(&mut vcx, "settings-popout-close");
    window
        .read_with(&vcx, |view, _| {
            assert!(!view.popout_open);
            assert!(view.capturing_bind_id.is_empty());
        })
        .unwrap();
    assert!(vcx.debug_bounds("settings-panel-geral").is_none());

    // Sem captura pendente, tecla solta após fechar não emite CaptureHotkey.
    vcx.simulate_keystrokes("alt-f5");
    assert!(cmd_rx.try_recv().is_err());
}

// 7. "Restaurar Padrões" emite ResetDefaultHotkeys (aba Atalhos).
#[gpui::test]
async fn reset_hotkeys_button_emits_command(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "atalhos");
    click(&mut vcx, "popout-reset-hotkeys");
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::ResetDefaultHotkeys)
    ));
}

// 8. Stepper respeita os limites das capacidades do daemon (aba Vídeo).
#[gpui::test]
async fn stepper_clamps_to_caps(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "video");
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            caps: luna_stream_proto::SystemCapabilitiesResult {
                max_replay_secs: 60,
                ..Default::default()
            },
            prefs: luna_stream_ui::config::UiPreferences {
                replay_duration_secs: 58,
                ..Default::default()
            },
            ..Default::default()
        },
    );

    // 58 + 5 > 60 → trava em 60.
    click(&mut vcx, "popout-replay-duration-inc");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => {
            assert_eq!(prefs.replay_duration_secs, 60)
        }
        other => panic!("comando inesperado: {other:?}"),
    }

    // Mínimo 5: decrementar a partir de 5 não passa de 5.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            prefs_revision: 1,
            caps: luna_stream_proto::SystemCapabilitiesResult {
                max_replay_secs: 60,
                ..Default::default()
            },
            prefs: luna_stream_ui::config::UiPreferences {
                replay_duration_secs: 5,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    click(&mut vcx, "popout-replay-duration-dec");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => {
            assert_eq!(prefs.replay_duration_secs, 5)
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

// 9. Vídeo/Áudio ficam sem clique e mostram aviso durante gravação ou replay;
//    Geral continua funcionando e os controles voltam ao parar.
#[gpui::test]
async fn video_and_audio_controls_lock_during_capture(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "video");
    assert!(vcx.debug_bounds("settings-lock-banner").is_none());

    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            recording: true,
            ..audio_snapshot()
        },
    );
    assert!(vcx.debug_bounds("settings-lock-banner").is_some());
    for selector in [
        "popout-replay-duration-inc",
        "popout-bitrate-inc",
        "popout-fps-inc",
        "popout-resolution",
        "popout-format-mkv",
    ] {
        click(&mut vcx, selector);
    }
    assert!(cmd_rx.try_recv().is_err());
    assert!(vcx.debug_bounds("popout-resolution-opt-0").is_none());

    switch_tab(&mut vcx, "audio");
    assert!(vcx.debug_bounds("settings-lock-banner").is_some());
    for selector in [
        "popout-audio-profile-game",
        "popout-noise-off",
        "popout-output-device",
        "popout-mic-device",
    ] {
        click(&mut vcx, selector);
    }
    assert!(cmd_rx.try_recv().is_err());
    assert!(vcx.debug_bounds("popout-output-device-opt-1").is_none());
    assert!(vcx.debug_bounds("popout-mic-device-opt-1").is_none());

    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            replay_active: true,
            ..audio_snapshot()
        },
    );
    switch_tab(&mut vcx, "video");
    assert!(vcx.debug_bounds("settings-lock-banner").is_some());
    click(&mut vcx, "popout-format-mkv");
    assert!(cmd_rx.try_recv().is_err());

    switch_tab(&mut vcx, "geral");
    click(&mut vcx, "popout-clear-after-save");
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::UpdatePreferences(_))
    ));

    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            prefs_revision: 1,
            ..audio_snapshot()
        },
    );
    switch_tab(&mut vcx, "video");
    assert!(vcx.debug_bounds("settings-lock-banner").is_none());
    click(&mut vcx, "popout-format-mkv");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => {
            assert_eq!(prefs.format, luna_stream_proto::ContainerFormat::Mkv)
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

// 10. Escape fecha o dropdown quando não há captura em curso.
#[gpui::test]
async fn escape_closes_popout_without_capture(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_popout(cx).await;
    let _ = cmd_rx.try_recv(); // consome o RefreshAudioDevices do clique na engrenagem
    vcx.simulate_keystrokes("escape");
    window
        .read_with(&vcx, |view, _| assert!(!view.popout_open))
        .unwrap();
}

// 11. Clique fora do card (backdrop à esquerda) fecha o dropdown sem afetar
//     os controles internos (o gpui 0.3 não tem z-index; o backdrop cobre só
//     a área externa ao card para não capturar cliques internos).
#[gpui::test]
async fn backdrop_click_closes_popout(cx: &mut TestAppContext) {
    let (window, _cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.simulate_window_resize(*window, Size::new(px(480.), px(3000.)));
    vcx.run_until_parked();
    click(&mut vcx, "settings-gear");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("settings-popout-backdrop").is_some());

    // Um controle interno do card continua clicável sem fechar o dropdown.
    click(&mut vcx, "popout-clear-after-save");
    window
        .read_with(&vcx, |view, _| assert!(view.popout_open))
        .unwrap();

    // Clique no backdrop fecha. O backdrop cobre a janela inteira, então o
    // ponto de clique precisa ficar fora do card (que começa em x=68 nesta
    // janela de 480px).
    vcx.simulate_click(Point::new(px(10.), px(400.)), gpui::Modifiers::none());
    vcx.run_until_parked();
    window
        .read_with(&vcx, |view, _| assert!(!view.popout_open))
        .unwrap();
}

// 12. A aba Atalhos não oferece mais "Duração do Clipe": o controle saiu da
//     UI (a preferência segue com o padrão e é enviada ao daemon).
#[gpui::test]
async fn atalhos_tab_has_no_clip_duration_stepper(cx: &mut TestAppContext) {
    let (_window, _cmd_rx, mut vcx) = open_popout(cx).await;
    switch_tab(&mut vcx, "atalhos");
    assert!(vcx.debug_bounds("popout-clip-duration-inc").is_none());
    assert!(vcx.debug_bounds("popout-clip-duration-dec").is_none());
}
