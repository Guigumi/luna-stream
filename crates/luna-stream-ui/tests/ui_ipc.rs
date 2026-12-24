use std::time::{Duration, Instant};

use luna_stream_ui::gallery::{GalleryFilter, MediaKind};
use luna_stream_ui::supervisor::{UiCommand, UiSnapshot};
use luna_stream_ui::ui_ipc::{
    ChildEvent, ChildMessage, HostMessage, HostUi, LatestSnapshot, loop_should_exit, should_spawn,
    should_start_hidden,
};
use tokio::sync::mpsc;

#[test]
fn latest_snapshot_latest_wins() {
    let slot = LatestSnapshot::<u32>::new();
    slot.set(1);
    slot.set(2);
    assert_eq!(slot.take(), Some(2));
    assert_eq!(slot.take(), None);
}

#[test]
fn latest_snapshot_detects_unchanged() {
    let slot = LatestSnapshot::<u32>::new();
    assert!(!slot.is_same(&1));
    slot.set(1);
    assert!(slot.is_same(&1));
    assert!(!slot.is_same(&2));
    let _ = slot.take();
    assert!(!slot.is_same(&1));
}

#[test]
fn should_spawn_guard() {
    assert!(!should_spawn(true));
    assert!(should_spawn(false));
}

#[test]
fn loop_should_exit_no_tray() {
    assert!(loop_should_exit(false));
    assert!(!loop_should_exit(true));
}

#[test]
fn messages_roundtrip() {
    let snap = UiSnapshot {
        daemon_connected: true,
        error_banner: "falha de teste".into(),
        ..Default::default()
    };
    let json = serde_json::to_string(&HostMessage::Snapshot(snap)).unwrap();
    match serde_json::from_str::<HostMessage>(&json).unwrap() {
        HostMessage::Snapshot(s) => assert!(s.daemon_connected),
        other => panic!("mensagem inesperada: {other:?}"),
    }

    let cmd = UiCommand::UpdateGalleryFilter(GalleryFilter {
        kind: Some(MediaKind::Clip),
        ..Default::default()
    });
    let json = serde_json::to_string(&ChildMessage::Command(cmd)).unwrap();
    assert!(matches!(
        serde_json::from_str::<ChildMessage>(&json).unwrap(),
        ChildMessage::Command(UiCommand::UpdateGalleryFilter(_))
    ));
}

/// Cobre `should_start_hidden` (movido de lib.rs para ui_ipc.rs); o teste que o
/// exercitava vivia em tests/ui_headless.rs, removido no cutover.
#[test]
fn should_start_hidden_respects_tray() {
    assert!(should_start_hidden(true, false, true));
    assert!(should_start_hidden(false, true, true));
    assert!(!should_start_hidden(true, true, false));
}

/// O stdout do filho É o protocolo: qualquer linha que não seja NDJSON (ex.:
/// log gravado em stdout) é descartada pelo host e quebra a conversa.
#[test]
fn child_stdout_carries_only_protocol() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_luna-stream-ui"))
        .env("LUNA_STREAM_LOG", "debug")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .expect("falha ao executar o filho da UI");

    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
        assert!(
            serde_json::from_str::<ChildMessage>(line).is_ok(),
            "linha fora do protocolo no stdout do filho: {line}"
        );
    }
}

/// Filho descartável: emite um comando válido e sai (EOF ⇒ `ChildEvent::Dead`).
#[test]
fn host_ui_spawns_child_routes_command_and_reports_death() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake-child");
    std::fs::write(
        &script,
        "#!/bin/sh\necho '{\"Command\":\"DismissError\"}'\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
    let (overlay_tx, _overlay_rx) = std::sync::mpsc::channel();
    // Sem tray: a morte da janela deve derrubar o host.
    let mut ui = HostUi::with_child_bin(cmd_tx, overlay_tx, false, Some(script));
    let mut events = ui.take_events_rx().unwrap();

    ui.show();
    assert!(ui.is_alive());

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "filho da UI não respondeu");
        let Ok(event) = events.try_recv() else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let dead = matches!(event, ChildEvent::Dead(_));
        ui.handle_event(event);
        if dead {
            break;
        }
    }

    assert!(!ui.is_alive());
    let mut commands = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        commands.push(cmd);
    }
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, UiCommand::DismissError))
    );
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, UiCommand::WindowVisibilityChanged(false)))
    );
    assert!(matches!(commands.last(), Some(UiCommand::Quit)));
}
