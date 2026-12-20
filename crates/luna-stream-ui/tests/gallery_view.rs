use gpui::{Modifiers, Point, TestAppContext, VisualTestContext, prelude::*};
use luna_stream_ui::app::{RootView, Tab};
use luna_stream_ui::gallery::{GalleryItem, GallerySortField, MediaKind, SortOrder};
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

/// Abre a raiz já na aba Galeria; devolve handle, canal de comandos e o contexto visual.
async fn open_gallery(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<RootView>,
    mpsc::UnboundedReceiver<UiCommand>,
    VisualTestContext,
) {
    let (window, cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    window
        .update(&mut vcx, |view, _, cx| {
            view.active_tab = Tab::Gallery;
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

fn apply(window: &gpui::WindowHandle<RootView>, vcx: &mut VisualTestContext, snap: UiSnapshot) {
    window
        .update(vcx, |view, _, cx| {
            view.apply_snapshot(snap);
            cx.notify();
        })
        .unwrap();
    vcx.run_until_parked();
}

#[gpui::test]
async fn kind_filter_chip_sends_update_gallery_filter(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_gallery(cx).await;
    click(&mut vcx, "gallery-filters");
    vcx.run_until_parked();
    click(&mut vcx, "gallery-kind-clip");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGalleryFilter(f)) => {
            assert_eq!(f.kind, Some(MediaKind::Clip));
            assert_eq!(f.format, None);
            assert_eq!(f.date, None);
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

#[gpui::test]
async fn sort_chip_sends_update_gallery_sort(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_gallery(cx).await;
    click(&mut vcx, "gallery-sort-size");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGallerySort { field, order }) => {
            assert_eq!(field, GallerySortField::Size);
            assert_eq!(order, SortOrder::Desc);
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

#[gpui::test]
async fn empty_state_renders_message(cx: &mut TestAppContext) {
    let (window, _cmd_rx, mut vcx) = open_gallery(cx).await;
    // Sem itens (filtro de data ativo) → mensagem vazia.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            filter_date: "2026-12-17".into(),
            ..Default::default()
        },
    );
    assert!(vcx.debug_bounds("gallery-empty").is_some());
    // Com itens → some.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            gallery_items: vec![item(0)],
            ..Default::default()
        },
    );
    assert!(vcx.debug_bounds("gallery-empty").is_none());
    assert!(vcx.debug_bounds("gallery-open-0").is_some());
}

#[gpui::test]
async fn delete_confirmation_flow(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_gallery(cx).await;
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            gallery_items: vec![item(0)],
            ..Default::default()
        },
    );
    // 1º passo: Excluir envia RequestDeleteMedia.
    click(&mut vcx, "gallery-delete-0");
    match cmd_rx.try_recv() {
        Ok(UiCommand::RequestDeleteMedia(path)) => {
            assert_eq!(path, Path::new("/tmp/clip-0.mp4"))
        }
        other => panic!("comando inesperado: {other:?}"),
    }
    // Backend marca o item como pendente → UI de confirmação aparece.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            gallery_items: vec![item(0)],
            confirming_delete_path: "/tmp/clip-0.mp4".into(),
            ..Default::default()
        },
    );
    assert!(vcx.debug_bounds("gallery-confirm-delete").is_some());
    assert!(vcx.debug_bounds("gallery-cancel-delete").is_some());
    assert!(vcx.debug_bounds("gallery-delete-0").is_none());
    // 2º passo: Confirmar envia ConfirmDeleteMedia.
    click(&mut vcx, "gallery-confirm-delete");
    match cmd_rx.try_recv() {
        Ok(UiCommand::ConfirmDeleteMedia(path)) => {
            assert_eq!(path, Path::new("/tmp/clip-0.mp4"))
        }
        other => panic!("comando inesperado: {other:?}"),
    }
    // Cancelar envia CancelDeleteMedia.
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            gallery_items: vec![item(0)],
            confirming_delete_path: "/tmp/clip-0.mp4".into(),
            ..Default::default()
        },
    );
    click(&mut vcx, "gallery-cancel-delete");
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(UiCommand::CancelDeleteMedia)
    ));
}

#[gpui::test]
async fn undo_banner_visible_only_with_flag(cx: &mut TestAppContext) {
    let (window, mut cmd_rx, mut vcx) = open_gallery(cx).await;
    assert!(vcx.debug_bounds("gallery-undo-banner").is_none());
    apply(
        &window,
        &mut vcx,
        UiSnapshot {
            undo_banner_visible: true,
            ..Default::default()
        },
    );
    assert!(vcx.debug_bounds("gallery-undo-banner").is_some());
    click(&mut vcx, "gallery-undo");
    assert!(matches!(cmd_rx.try_recv(), Ok(UiCommand::UndoDeleteClip)));
}
