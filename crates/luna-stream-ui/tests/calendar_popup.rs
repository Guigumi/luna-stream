use gpui::{Modifiers, Point, TestAppContext, VisualTestContext, prelude::*};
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

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("elemento '{selector}' não renderizado"));
    let center: Point<gpui::Pixels> = bounds.center();
    cx.simulate_click(center, Modifiers::none());
}

/// Abre a Galeria com "hoje" em 08/11/2026 e naviga até o popup do calendário
/// (aba Galeria → botão Filtros → gatilho de Data). Portado do antigo
/// `CalendarPopupTestWindow` (Slint), agora sobre `#[gpui::test]`.
async fn open_calendar(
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
            view.apply_snapshot(UiSnapshot {
                current_year: 2026,
                current_month: 11,
                current_day: 8,
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    vcx.run_until_parked();
    click(&mut vcx, "gallery-filters");
    vcx.run_until_parked();
    click(&mut vcx, "gallery-date-trigger");
    vcx.run_until_parked();
    (window, cmd_rx, vcx)
}

#[gpui::test]
async fn open_shows_current_month_with_today(cx: &mut TestAppContext) {
    let (_window, _cmd_rx, mut vcx) = open_calendar(cx).await;
    assert!(vcx.debug_bounds("calendar-popup").is_some());
    // Novembro de 2026: dia 1 é domingo; 8 (hoje) e 15 existem como células do mês.
    assert!(vcx.debug_bounds("calendar-day-2026-11-08").is_some());
    assert!(vcx.debug_bounds("calendar-day-2026-11-15").is_some());
    // Células de dezembro ainda não são "do mês" exibido.
    assert!(vcx.debug_bounds("calendar-day-2026-12-01").is_none());
}

#[gpui::test]
async fn select_day_sends_filter_with_date_and_end_date(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_calendar(cx).await;
    // Primeiro clique: dia único (date == end_date).
    click(&mut vcx, "calendar-day-2026-11-15");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGalleryFilter(f)) => {
            assert_eq!(f.date.as_deref(), Some("2026-11-15"));
            assert_eq!(f.end_date.as_deref(), Some("2026-11-15"));
        }
        other => panic!("comando inesperado: {other:?}"),
    }
    // Segundo clique após o início: estende para um intervalo.
    click(&mut vcx, "calendar-day-2026-11-20");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGalleryFilter(f)) => {
            assert_eq!(f.date.as_deref(), Some("2026-11-15"));
            assert_eq!(f.end_date.as_deref(), Some("2026-11-20"));
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

#[gpui::test]
async fn inverted_range_swaps_dates(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_calendar(cx).await;
    click(&mut vcx, "calendar-day-2026-11-20");
    let _ = cmd_rx.try_recv();
    click(&mut vcx, "calendar-day-2026-11-15");
    // Segundo clique anterior ao início inverte o período.
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGalleryFilter(f)) => {
            assert_eq!(f.date.as_deref(), Some("2026-11-15"));
            assert_eq!(f.end_date.as_deref(), Some("2026-11-20"));
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

#[gpui::test]
async fn same_day_second_click_closes_pending_range(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_calendar(cx).await;
    click(&mut vcx, "calendar-day-2026-11-15");
    click(&mut vcx, "calendar-day-2026-11-15");
    // Um filtro por clique: consome os dois antes do próximo.
    let _ = cmd_rx.try_recv();
    let _ = cmd_rx.try_recv();
    // Com o período fechado, o próximo clique inicia um novo.
    click(&mut vcx, "calendar-day-2026-11-20");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGalleryFilter(f)) => {
            assert_eq!(f.date.as_deref(), Some("2026-11-20"));
            assert_eq!(f.end_date.as_deref(), Some("2026-11-20"));
        }
        other => panic!("comando inesperado: {other:?}"),
    }
}

#[gpui::test]
async fn clear_resets_date_filter_and_closes(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_calendar(cx).await;
    click(&mut vcx, "calendar-day-2026-11-15");
    let _ = cmd_rx.try_recv(); // consome o filtro do clique no dia
    click(&mut vcx, "calendar-clear");
    match cmd_rx.try_recv() {
        Ok(UiCommand::UpdateGalleryFilter(f)) => {
            assert_eq!(f.date, None);
            assert_eq!(f.end_date, None);
        }
        other => panic!("comando inesperado: {other:?}"),
    }
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("calendar-popup").is_none());
}

#[gpui::test]
async fn calendar_open_hides_filter_chips_until_closed(cx: &mut TestAppContext) {
    let (_window, _cmd_rx, mut vcx) = open_calendar(cx).await;
    // Com o calendário aberto, os chips de Tipo/Formato somem para dar espaço
    // ao popup; o gatilho de data permanece visível.
    assert!(vcx.debug_bounds("gallery-kind-all").is_none());
    assert!(vcx.debug_bounds("gallery-format-mp4").is_none());
    assert!(vcx.debug_bounds("gallery-date-trigger").is_some());
    // Clicar o gatilho de volta restaura os chips.
    click(&mut vcx, "gallery-date-trigger");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("gallery-kind-all").is_some());
    assert!(vcx.debug_bounds("gallery-format-mp4").is_some());
}

#[gpui::test]
async fn month_navigation_updates_displayed_month(cx: &mut TestAppContext) {
    let (_window, mut cmd_rx, mut vcx) = open_calendar(cx).await;
    assert!(vcx.debug_bounds("calendar-day-2026-11-15").is_some());
    // Próximo mês → dezembro de 2026.
    click(&mut vcx, "calendar-next");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("calendar-day-2026-12-15").is_some());
    assert!(vcx.debug_bounds("calendar-day-2026-11-15").is_none());
    // Mês anterior → volta para novembro de 2026.
    click(&mut vcx, "calendar-prev");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("calendar-day-2026-11-15").is_some());
    // Navegação não envia comando de filtro.
    assert!(cmd_rx.try_recv().is_err());
}
