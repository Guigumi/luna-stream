use gpui::{TestAppContext, VisualTestContext, prelude::*};
use luna_stream_ui::app::{RootView, Tab};
use luna_stream_ui::supervisor::{UiCommand, UiSnapshot};
use tokio::sync::mpsc;

async fn open_root(cx: &mut TestAppContext) -> gpui::WindowHandle<RootView> {
    let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel::<UiCommand>();
    cx.update(move |cx| {
        cx.open_window(Default::default(), move |_, cx| {
            cx.new(|_| RootView::new(cmd_tx.clone()))
        })
    })
    .await
    .unwrap()
}

#[gpui::test]
async fn tab_switch_changes_render(cx: &mut TestAppContext) {
    let window = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    window
        .update(&mut cx, |view, _, _| view.active_tab = Tab::Gallery)
        .unwrap();
    window
        .read_with(&cx, |view, _| assert_eq!(view.active_tab, Tab::Gallery))
        .unwrap();
}

#[gpui::test]
async fn snapshot_applied_on_show(cx: &mut TestAppContext) {
    let window = open_root(cx).await;
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let snap = UiSnapshot {
        daemon_connected: true,
        ..Default::default()
    };
    window
        .update(&mut cx, |view, _, _| view.apply_snapshot(snap))
        .unwrap();
    window
        .read_with(&cx, |view, _| assert!(view.snapshot.daemon_connected))
        .unwrap();
}
