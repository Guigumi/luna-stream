use gpui::{Point, Size, TestAppContext, VisualTestContext, prelude::*, px};
use luna_stream_proto::AudioDeviceEntry;
use luna_stream_ui::app::{RootView, Tab};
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

/// Abre a raiz na aba Ajustes com janela alta o bastante para todas as seções
/// ficarem visíveis sem rolagem (cliques exigem hit test real).
async fn open_settings(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<RootView>,
    mpsc::UnboundedReceiver<UiCommand>,
    VisualTestContext,
) {
    let (window, cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.simulate_window_resize(*window, Size::new(px(480.), px(3000.)));
    window
        .update(&mut vcx, |view, _, cx| {
            view.active_tab = Tab::Settings;
            cx.notify();
        })
        .unwrap();
    vcx.run_until_parked();
    (window, cmd_rx, vcx)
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

// 1. Toggle de switch emite UpdatePreferences com o valor trocado.
#[gpui::test]
async fn switch_toggle_emits_update_preferences_with_flipped_value(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_settings(cx).await;
    assert!(vcx.debug_bounds("settings-clear-after-save").is_some());

    click(&mut vcx, "settings-clear-after-save");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert!(prefs.clear_after_save),
        other => panic!("comando inesperado: {other:?}"),
    }

    // O host ecoa o snapshot atualizado; o switch passa a ler o valor novo.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            prefs: luna_stream_ui::config::UiPreferences {
                clear_after_save: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    click(&mut vcx, "settings-clear-after-save");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert!(!prefs.clear_after_save),
        other => panic!("comando inesperado: {other:?}"),
    }
}

// 2. Seleção de dispositivo de áudio emite preferência com o device escolhido.
//    Porta do `audio_device_selectors_populate_labels_and_mic_off_option` removido
//    na Task 4: rótulos reais, opção "Desativar microfone" e índice restaurado.
#[gpui::test]
async fn audio_device_select_emits_chosen_device(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_settings(cx).await;
    apply(&window, &mut vcx, audio_snapshot());

    // Mic: Padrão + 2 dispositivos + Desativar.
    click(&mut vcx, "settings-mic-device");
    assert!(vcx.debug_bounds("settings-mic-device-opt-0").is_some());
    assert!(vcx.debug_bounds("settings-mic-device-opt-1").is_some());
    assert!(vcx.debug_bounds("settings-mic-device-opt-2").is_some());
    assert!(vcx.debug_bounds("settings-mic-device-opt-3").is_some());

    click(&mut vcx, "settings-mic-device-opt-2");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert_eq!(prefs.mic_device, "mic-b"),
        other => panic!("comando inesperado: {other:?}"),
    }

    // Selecionar fecha a lista; reabrir para escolher "Desativar microfone".
    click(&mut vcx, "settings-mic-device");
    click(&mut vcx, "settings-mic-device-opt-3");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert_eq!(prefs.mic_device, "off"),
        other => panic!("comando inesperado: {other:?}"),
    }

    // Saída: rótulo do dispositivo presente e seleção envia o id.
    click(&mut vcx, "settings-output-device");
    click(&mut vcx, "settings-output-device-opt-1");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => assert_eq!(prefs.output_device, "out-1"),
        other => panic!("comando inesperado: {other:?}"),
    }
}

// 3. Captura: tecla capturada emite CaptureHotkey{bind_id, trigger} e limpa
//    capturing_bind_id.
#[gpui::test]
async fn captured_key_emits_capture_hotkey_and_clears(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_settings(cx).await;

    click(&mut vcx, "settings-hotkey-alter-save_clip");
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

// 4. Escape limpa a captura sem emitir comando.
#[gpui::test]
async fn escape_clears_capture_without_command(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_settings(cx).await;
    click(&mut vcx, "settings-hotkey-alter-toggle_capture");
    window
        .read_with(&vcx, |view, _| {
            assert_eq!(view.capturing_bind_id, "toggle_capture")
        })
        .unwrap();

    vcx.simulate_keystrokes("escape");
    assert!(cmd_rx.try_recv().is_err());
    window
        .read_with(&vcx, |view, _| assert!(view.capturing_bind_id.is_empty()))
        .unwrap();
}

// 5. Modificador sozinho não emite nada e mantém a captura aberta.
#[gpui::test]
async fn modifier_only_keeps_capture_and_emits_nothing(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_settings(cx).await;
    click(&mut vcx, "settings-hotkey-alter-toggle_record");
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

// 6. Popout abre com a engrenagem (refresh de dispositivos), mostra os 4 painéis
//    e fecha pelo botão. Porta do `open_settings_popout_and_refreshes_audio_devices`.
#[gpui::test]
async fn popout_opens_with_gear_and_shows_four_panels(cx: &mut TestAppContext) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    click(&mut vcx, "settings-gear");
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::RefreshAudioDevices)
    ));
    window
        .read_with(&vcx, |view, _| assert!(view.popout_open))
        .unwrap();

    for panel in [
        "settings-panel-geral",
        "settings-panel-video",
        "settings-panel-audio",
        "settings-panel-hotkeys",
    ] {
        assert!(
            vcx.debug_bounds(panel).is_some(),
            "painel '{panel}' não renderizado no popout"
        );
    }

    // Captura de atalho iniciada via "Alterar" não pode sobreviver ao
    // fechamento do popout (o painel Atalhos fica abaixo da rolagem).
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

// 7. "Restaurar Padrões" emite ResetDefaultHotkeys.
#[gpui::test]
async fn reset_hotkeys_button_emits_command(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_settings(cx).await;
    click(&mut vcx, "settings-reset-hotkeys");
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::ResetDefaultHotkeys)
    ));
}

// 8. Stepper respeita os limites das capacidades do daemon.
#[gpui::test]
async fn stepper_clamps_to_caps(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_settings(cx).await;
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
    click(&mut vcx, "settings-replay-duration-inc");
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
    click(&mut vcx, "settings-replay-duration-dec");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdatePreferences(prefs)) => {
            assert_eq!(prefs.replay_duration_secs, 5)
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}
