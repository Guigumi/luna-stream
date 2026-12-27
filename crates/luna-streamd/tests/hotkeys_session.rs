use luna_stream_proto::{
    ContainerFormat, HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE, HOTKEY_TOGGLE_RECORD,
    HOTKEY_TOGGLE_WINDOW, HotkeyBinding, HotkeysConfigureParams, RecordStartParams, SourceKind,
};
use luna_streamd::hotkey::{
    HotkeyAction, HotkeyHandle, action_for_shortcut_id, parse_activated_body, triggers_match,
};
use luna_streamd::session::{SessionManager, needs_rebind};
use luna_streamd::token_store::TokenStore;
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;

#[test]
fn test_action_for_stable_shortcut_ids() {
    assert_eq!(
        action_for_shortcut_id(HOTKEY_SAVE_CLIP),
        Some(HotkeyAction::SaveClip)
    );
    assert_eq!(
        action_for_shortcut_id(HOTKEY_TOGGLE_RECORD),
        Some(HotkeyAction::ToggleRecord)
    );
    assert_eq!(
        action_for_shortcut_id(HOTKEY_TOGGLE_CAPTURE),
        Some(HotkeyAction::ToggleCapture)
    );
    assert_eq!(
        action_for_shortcut_id(HOTKEY_TOGGLE_WINDOW),
        Some(HotkeyAction::ToggleWindow)
    );
    assert_eq!(action_for_shortcut_id("save_clip_alt_f8"), None);
}

#[test]
fn test_parse_activated_standard_signal() {
    use ashpd::zbus::zvariant::{OwnedObjectPath, OwnedValue};
    use std::collections::HashMap;

    let session =
        OwnedObjectPath::try_from("/org/freedesktop/portal/desktop/session/1_1/luna").unwrap();
    let opts = HashMap::<String, OwnedValue>::new();
    let msg = ashpd::zbus::Message::signal(
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.GlobalShortcuts",
        "Activated",
    )
    .unwrap()
    .build(&(session.clone(), HOTKEY_SAVE_CLIP.to_string(), 42u64, opts))
    .unwrap();

    let (got_session, got_id) =
        parse_activated_body(&msg.body()).expect("sinal padrão (o,s,t,a{sv})");
    assert_eq!(got_session, session);
    assert_eq!(got_id, HOTKEY_SAVE_CLIP);
}

#[test]
fn test_parse_activated_three_field_signal() {
    use ashpd::zbus::zvariant::OwnedObjectPath;

    let session =
        OwnedObjectPath::try_from("/org/freedesktop/portal/desktop/session/1_1/luna").unwrap();
    let msg = ashpd::zbus::Message::signal(
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.GlobalShortcuts",
        "Activated",
    )
    .unwrap()
    .build(&(session.clone(), HOTKEY_TOGGLE_RECORD.to_string(), 7u64))
    .unwrap();

    let (got_session, got_id) =
        parse_activated_body(&msg.body()).expect("sinal de 3 campos (o,s,t)");
    assert_eq!(got_session, session);
    assert_eq!(got_id, HOTKEY_TOGGLE_RECORD);
}

#[test]
fn test_triggers_match_ignores_case_and_separators() {
    assert!(triggers_match("ALT+F8", "Alt+F8"));
    assert!(triggers_match("CTRL+SHIFT+R", "ctrl+shift+r"));
    assert!(!triggers_match("ALT+F8", "ALT+F9"));
}

#[test]
fn test_needs_rebind_only_on_change_or_dead_listener() {
    let bindings = vec![HotkeyBinding {
        id: HOTKEY_SAVE_CLIP.into(),
        trigger: "ALT+F8".into(),
    }];
    assert!(!needs_rebind(&bindings, &bindings, true));
    assert!(needs_rebind(&bindings, &bindings, false));
    let changed = vec![HotkeyBinding {
        id: HOTKEY_SAVE_CLIP.into(),
        trigger: "ALT+F10".into(),
    }];
    assert!(needs_rebind(&bindings, &changed, true));
}

#[tokio::test]
async fn test_hotkey_handle_reports_finished_task() {
    let task = tokio::spawn(async {});
    let handle = HotkeyHandle::new(task.abort_handle());
    task.await.unwrap();
    assert!(
        handle.is_finished(),
        "task concluída deve constar como morta"
    );

    let task2 = tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    let handle2 = HotkeyHandle::new(task2.abort_handle());
    assert!(!handle2.is_finished());
    handle2.close();
}

#[tokio::test]
async fn test_concurrent_configure_hotkeys_does_not_deadlock() {
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    let make_params = |trigger: &str| HotkeysConfigureParams {
        bindings: vec![HotkeyBinding {
            id: HOTKEY_SAVE_CLIP.into(),
            trigger: trigger.into(),
        }],
        record_defaults: RecordStartParams::default(),
        replay_defaults: Default::default(),
        clip_duration_secs: 30,
    };

    let (m1, m2) = (mgr.clone(), mgr.clone());
    let (t1, t2) = (token_store.clone(), token_store.clone());
    tokio::time::timeout(Duration::from_secs(30), async move {
        let a = tokio::spawn(async move { m1.configure_hotkeys(make_params("ALT+F8"), t1).await });
        let b = tokio::spawn(async move { m2.configure_hotkeys(make_params("ALT+F9"), t2).await });
        a.await.unwrap();
        b.await.unwrap();
    })
    .await
    .expect("duas configurações concorrentes não podem deadlockar");
}

#[tokio::test]
async fn test_session_manager_toggle_record_cycle() {
    gstreamer::init().expect("gst init");
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let output_file = dir.path().join("toggle_test.mp4");

    let mgr = SessionManager::new();

    // Configura defaults de gravação apontando para SourceKind::Test e arquivo de saída
    let defaults = RecordStartParams {
        source: SourceKind::Test,
        output: Some(output_file.clone()),
        ..Default::default()
    };

    mgr.configure_hotkeys(
        HotkeysConfigureParams {
            bindings: vec![
                HotkeyBinding {
                    id: HOTKEY_SAVE_CLIP.into(),
                    trigger: "Alt+F8".into(),
                },
                HotkeyBinding {
                    id: HOTKEY_TOGGLE_RECORD.into(),
                    trigger: "Alt+F9".into(),
                },
            ],
            record_defaults: defaults,
            replay_defaults: Default::default(),
            clip_duration_secs: 30,
        },
        token_store.clone(),
    )
    .await;

    // Estado inicial: não gravando
    let initial_status = mgr.record_status().await;
    assert!(!initial_status.recording);

    // 1º Toggle: inicia gravação
    mgr.trigger_hotkey_action(HotkeyAction::ToggleRecord, &token_store)
        .await;

    let recording_status = mgr.record_status().await;
    assert!(recording_status.recording);
    assert_eq!(recording_status.path, Some(output_file.clone()));

    // Aguarda 1200ms para ter dados no pipeline
    tokio::time::sleep(Duration::from_millis(1200)).await;

    // 2º Toggle: para a gravação
    mgr.trigger_hotkey_action(HotkeyAction::ToggleRecord, &token_store)
        .await;

    let stopped_status = mgr.record_status().await;
    assert!(!stopped_status.recording);
    assert!(
        output_file.exists(),
        "O arquivo gravado deve existir no disco"
    );
    let metadata = std::fs::metadata(&output_file).expect("metadata");
    assert!(metadata.len() > 1024, "Arquivo deve ter conteúdo gravado");
}

// Hotkey de pause: pausar/retomar a gravação ativa via trigger_hotkey_action.
#[tokio::test]
async fn toggle_pause_hotkey_pauses_recording() {
    gstreamer::init().expect("gst init");
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    mgr.record_start(
        RecordStartParams {
            output: Some(dir.path().join("hk_pause.mp4")),
            source: SourceKind::Test,
            format: ContainerFormat::Mp4,
            ..Default::default()
        },
        &token_store,
    )
    .await
    .expect("start");

    mgr.trigger_hotkey_action(HotkeyAction::TogglePauseRecord, &token_store)
        .await;
    assert!(
        mgr.record_status().await.paused,
        "hotkey de pause deve pausar a gravação"
    );

    mgr.trigger_hotkey_action(HotkeyAction::TogglePauseRecord, &token_store)
        .await;
    assert!(!mgr.record_status().await.paused);

    mgr.record_stop().await.expect("stop");
}

#[tokio::test]
async fn test_notify_functions_dispatch_overlay_to_ui_socket() {
    let dir = tempdir().unwrap();
    let sock_dir = dir.path().join("luna-stream");
    std::fs::create_dir_all(&sock_dir).unwrap();
    let sock_path = sock_dir.join("ui.sock");

    let listener = tokio::net::UnixListener::bind(&sock_path).unwrap();

    let payload = serde_json::json!({
        "kind": "ClipSaved",
        "title": "Clipe salvo",
        "subtitle": "test_clip_123.mp4",
    });
    let json = serde_json::to_string(&payload).unwrap();

    let sock_clone = sock_path.clone();
    tokio::spawn(async move {
        luna_streamd::hotkey::dispatch_overlay_to_socket(&sock_clone, &json).await;
    });

    let (mut stream, _) = listener.accept().await.unwrap();
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    assert!(line.starts_with("overlay:"));
    let json_str = line.trim().strip_prefix("overlay:").unwrap();
    let val: serde_json::Value = serde_json::from_str(json_str).unwrap();
    assert_eq!(val["kind"], "ClipSaved");
    assert_eq!(val["title"], "Clipe salvo");
    assert_eq!(val["subtitle"], "test_clip_123.mp4");
}

#[tokio::test]
async fn test_window_toggle_dispatch_to_ui_socket() {
    let dir = tempdir().unwrap();
    let sock_path = dir.path().join("ui.sock");
    let listener = tokio::net::UnixListener::bind(&sock_path).unwrap();

    let sock_clone = sock_path.clone();
    tokio::spawn(async move {
        luna_streamd::hotkey::dispatch_window_toggle_to_socket(&sock_clone).await;
    });

    let (mut stream, _) = listener.accept().await.unwrap();
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    assert_eq!(line.trim(), "window:toggle");
}
