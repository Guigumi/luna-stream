use gpui::{Modifiers, Point, TestAppContext, VisualTestContext, prelude::*};
use luna_stream_ui::app::RootView;
use luna_stream_ui::gallery::{GalleryItem, MediaKind};
use luna_stream_ui::supervisor::{UiCommand, UiSnapshot};
use std::path::Path;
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

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("elemento '{selector}' não renderizado"));
    let center: Point<gpui::Pixels> = bounds.center();
    cx.simulate_click(center, Modifiers::none());
}

fn item(index: usize) -> GalleryItem {
    GalleryItem {
        path: format!("/tmp/clip-{index}.mp4").into(),
        file_name: format!("clip-{index}.mp4"),
        title: format!("Clip {index}"),
        kind: MediaKind::Clip,
        format: "mp4".into(),
        year: 2026,
        month: 12,
        day: 17,
        date_label: "17/12/2026".into(),
        size_bytes: 1024,
        size_label: "1 KB".into(),
        duration_ms: 1000,
        duration_label: "00:01".into(),
        sort_timestamp_ms: index as u128,
        thumb_path: None,
        probed: true,
    }
}

#[gpui::test]
async fn toggle_replay_sends_command(cx: &mut TestAppContext) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    click(&mut cx, "home-toggle-replay");
    assert!(matches!(cmd_rx.try_recv(), Ok(UiCommand::ToggleReplay)));
}

#[gpui::test]
async fn record_card_reflects_snapshot(cx: &mut TestAppContext) {
    let (window, _cmd_rx) = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    // parada: só o botão principal existe
    assert!(cx.debug_bounds("home-toggle-record").is_some());
    assert!(cx.debug_bounds("home-toggle-pause").is_none());
    assert!(cx.debug_bounds("home-record-status").is_none());

    window
        .update(&mut cx, |view, _, cx| {
            view.apply_snapshot(UiSnapshot {
                recording: true,
                record_paused: true,
                record_status_label: "00:42 · 12 MB".into(),
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("home-toggle-pause").is_some());
    assert!(cx.debug_bounds("home-record-status").is_some());
}

#[gpui::test]
async fn record_commands_are_sent(cx: &mut TestAppContext) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    click(&mut cx, "home-toggle-record");
    assert!(matches!(cmd_rx.try_recv(), Ok(UiCommand::ToggleRecord)));

    window
        .update(&mut cx, |view, _, cx| {
            view.apply_snapshot(UiSnapshot {
                recording: true,
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    click(&mut cx, "home-toggle-pause");
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::TogglePauseRecord)
    ));
}

#[gpui::test]
async fn save_clip_unavailable_when_not_allowed(cx: &mut TestAppContext) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    // can_save_clip false (padrão): o botão existe, mas o clique não envia nada
    click(&mut cx, "home-save-clip");
    assert!(cmd_rx.try_recv().is_err());
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let a11y = window
        .update(&mut cx, |_, window, _| window.debug_a11y_tree_json())
        .unwrap()
        .unwrap();
    assert!(a11y.contains("Salvar clipe indisponível"));

    window
        .update(&mut cx, |view, _, cx| {
            view.apply_snapshot(UiSnapshot {
                can_save_clip: true,
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    click(&mut cx, "home-save-clip");
    assert!(matches!(cmd_rx.try_recv(), Ok(UiCommand::SaveClip)));
}

#[gpui::test]
async fn recent_items_render_and_open_media(cx: &mut TestAppContext) {
    let (window, mut cmd_rx) = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("home-recent-empty").is_some());

    window
        .update(&mut cx, |view, _, cx| {
            view.apply_snapshot(UiSnapshot {
                recent_items: vec![item(0), item(1)],
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("home-recent-empty").is_none());
    assert!(cx.debug_bounds("home-recent-item-0").is_some());
    assert!(cx.debug_bounds("home-recent-item-1").is_some());

    click(&mut cx, "home-recent-item-0");
    match cmd_rx.try_recv() {
        Ok(UiCommand::OpenMedia(path)) => assert_eq!(path, Path::new("/tmp/clip-0.mp4")),
        other => panic!("comando inesperado: {other:?}"),
    }
}

/// PNG 1×1 transparente mínimo: só existe para o `img()` decodificar no teste.
const PNG_1PX: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x62, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// Paridade com a galeria: com `thumb_path` válido o card renderiza a
/// miniatura real; sem ela, só o placeholder.
#[gpui::test]
async fn recent_item_thumbnail_renders_when_thumb_path_exists(cx: &mut TestAppContext) {
    let (window, _cmd_rx) = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    window
        .update(&mut cx, |view, _, cx| {
            view.apply_snapshot(UiSnapshot {
                recent_items: vec![item(0)],
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("home-recent-thumb").is_none());

    let thumb = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(thumb.path(), PNG_1PX).unwrap();
    window
        .update(&mut cx, |view, _, cx| {
            let mut item = item(0);
            item.thumb_path = Some(thumb.path().to_path_buf());
            view.apply_snapshot(UiSnapshot {
                recent_items: vec![item],
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("home-recent-thumb").is_some());
}

/// Portado do `ui_headless.rs` removido na Task 4: a Home exibe até 6 itens.
#[test]
fn recent_items_capacity_is_six() {
    assert_eq!(
        luna_stream_ui::supervisor::RECENT_ITEMS_CAPACITY,
        6,
        "Home exibe até 6 itens recentes"
    );
}
