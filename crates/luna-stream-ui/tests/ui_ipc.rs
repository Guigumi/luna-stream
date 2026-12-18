use luna_stream_ui::gallery::{GalleryFilter, MediaKind};
use luna_stream_ui::supervisor::{UiCommand, UiSnapshot};
use luna_stream_ui::ui_ipc::{
    ChildMessage, HostMessage, LatestSnapshot, loop_should_exit, should_spawn, should_start_hidden,
};

#[test]
fn latest_snapshot_latest_wins() {
    let slot = LatestSnapshot::<u32>::new();
    slot.set(1);
    slot.set(2);
    assert_eq!(slot.take(), Some(2));
    assert_eq!(slot.take(), None);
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
