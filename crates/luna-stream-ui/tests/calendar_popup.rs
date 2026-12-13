use i_slint_backend_testing::init_no_event_loop;
use luna_stream_ui::CalendarPopupTestWindow;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

fn open_window() -> CalendarPopupTestWindow {
    init_no_event_loop();
    let window = CalendarPopupTestWindow::new().unwrap();
    window.show().unwrap();
    window
}

fn capture_selection(window: &CalendarPopupTestWindow) -> Arc<Mutex<Vec<(String, String)>>> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let calls_clone = calls.clone();
    window.on_date_selected(move |start, end| {
        calls_clone
            .lock()
            .unwrap()
            .push((start.to_string(), end.to_string()));
    });
    calls
}

fn label_from_iso(iso: &str) -> String {
    format!("{}/{}/{}", &iso[8..10], &iso[5..7], &iso[0..4])
}

fn select(window: &CalendarPopupTestWindow, iso: &str) {
    window.invoke_select_day(iso.into(), label_from_iso(iso).into());
}

#[test]
fn test_open_focuses_today_in_current_month() {
    let window = open_window();
    window.invoke_calendar_popup_show();

    assert!(window.get_calendar_popup_open());
    assert_eq!(window.get_calendar_view_month(), 11);
    assert_eq!(window.get_calendar_view_year(), 2026);
    // Nov 1, 2026 is a Sunday (index 0); today (day 8) is index 7.
    assert_eq!(window.get_calendar_focused_cell(), 7);
    assert_eq!(window.get_calendar_selected_day().as_str(), "2026-11-08");
    assert_eq!(window.get_calendar_today_date().as_str(), "2026-11-08");
}

#[test]
fn test_grid_dates_use_correct_weekday_offset() {
    let window = open_window();
    window.invoke_calendar_popup_show();

    window.set_calendar_set_focused_cell(0);
    assert_eq!(window.get_calendar_selected_day().as_str(), "2026-11-01");

    window.set_calendar_set_focused_cell(6);
    assert_eq!(window.get_calendar_selected_day().as_str(), "2026-11-07");

    // Nov has 30 days starting on Sunday: index 30 is Dec 1.
    window.set_calendar_set_focused_cell(30);
    assert_eq!(window.get_calendar_selected_day().as_str(), "2026-12-01");

    window.set_calendar_set_focused_cell(41);
    assert_eq!(window.get_calendar_selected_day().as_str(), "2026-12-12");
}

#[test]
fn test_click_selects_single_day_then_range() {
    let window = open_window();
    let calls = capture_selection(&window);
    window.invoke_calendar_popup_show();

    select(&window, "2026-11-08");
    assert_eq!(window.get_start_date().as_str(), "2026-11-08");
    assert_eq!(window.get_end_date().as_str(), "2026-11-08");
    assert_eq!(window.get_calendar_label().as_str(), "08/11/2026");
    assert!(
        window.get_calendar_popup_open(),
        "first click keeps the popup open"
    );

    select(&window, "2026-11-12");
    assert_eq!(window.get_start_date().as_str(), "2026-11-08");
    assert_eq!(window.get_end_date().as_str(), "2026-11-12");
    assert_eq!(
        window.get_calendar_label().as_str(),
        "08/11/2026 – 12/11/2026"
    );

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls.as_slice(),
        [
            ("2026-11-08".to_string(), "2026-11-08".to_string()),
            ("2026-11-08".to_string(), "2026-11-12".to_string()),
        ]
    );
}

#[test]
fn test_second_click_before_start_normalizes_range() {
    let window = open_window();
    window.invoke_calendar_popup_show();

    select(&window, "2026-11-12");
    select(&window, "2026-11-05");

    assert_eq!(window.get_start_date().as_str(), "2026-11-05");
    assert_eq!(window.get_end_date().as_str(), "2026-11-12");
    assert_eq!(
        window.get_calendar_label().as_str(),
        "05/11/2026 – 12/11/2026"
    );
}

#[test]
fn test_next_click_after_completed_range_starts_new_selection() {
    let window = open_window();
    window.invoke_calendar_popup_show();

    select(&window, "2026-11-08");
    select(&window, "2026-11-12");
    select(&window, "2026-11-20");

    assert_eq!(window.get_start_date().as_str(), "2026-11-20");
    assert_eq!(window.get_end_date().as_str(), "2026-11-20");
}

#[test]
fn test_double_click_same_day_keeps_only_that_day() {
    let window = open_window();
    window.invoke_calendar_popup_show();

    select(&window, "2026-11-15");
    select(&window, "2026-11-15");

    assert_eq!(window.get_start_date().as_str(), "2026-11-15");
    assert_eq!(window.get_end_date().as_str(), "2026-11-15");

    // A third click starts a new selection, dropping the old one.
    select(&window, "2026-11-20");
    assert_eq!(window.get_start_date().as_str(), "2026-11-20");
    assert_eq!(window.get_end_date().as_str(), "2026-11-20");
}

#[test]
fn test_month_navigation_does_not_change_selection() {
    let window = open_window();
    window.set_start_date("2026-11-08".into());
    window.set_end_date("2026-11-12".into());
    window.invoke_calendar_popup_show();

    window.invoke_navigate_prev_month();
    assert_eq!(window.get_calendar_view_month(), 10);
    assert_eq!(window.get_start_date().as_str(), "2026-11-08");
    assert_eq!(window.get_end_date().as_str(), "2026-11-12");

    window.invoke_navigate_next_month();
    window.invoke_navigate_next_month();
    assert_eq!(window.get_calendar_view_month(), 12);
    assert_eq!(window.get_start_date().as_str(), "2026-11-08");
    assert_eq!(window.get_end_date().as_str(), "2026-11-12");
}

#[test]
fn test_cancel_restores_previous_filter() {
    let window = open_window();
    let calls = capture_selection(&window);
    window.set_start_date("2026-11-08".into());
    window.set_end_date("2026-11-12".into());
    window.set_display_date("08/11/2026 – 12/11/2026".into());
    window.invoke_calendar_popup_show();

    select(&window, "2026-11-20");
    window.invoke_cancel_selection();

    assert_eq!(window.get_start_date().as_str(), "2026-11-08");
    assert_eq!(window.get_end_date().as_str(), "2026-11-12");
    assert_eq!(
        window.get_calendar_label().as_str(),
        "08/11/2026 – 12/11/2026"
    );
    assert!(!window.get_calendar_popup_open());

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls.last().unwrap(),
        &("2026-11-08".to_string(), "2026-11-12".to_string())
    );
}

#[test]
fn test_external_clear_is_kept_when_reopening_and_cancelling() {
    let window = open_window();
    let calls = capture_selection(&window);
    window.invoke_calendar_popup_show();
    select(&window, "2026-11-08");
    window.invoke_calendar_popup_close();

    // The backend clears the filter while the popup is closed.
    window.set_start_date("".into());
    window.set_end_date("".into());
    window.set_display_date("".into());

    window.invoke_calendar_popup_show();
    window.invoke_cancel_selection();

    assert_eq!(window.get_start_date().as_str(), "");
    assert_eq!(window.get_end_date().as_str(), "");
    assert_eq!(window.get_calendar_label().as_str(), "Selecionar data");

    let calls = calls.lock().unwrap();
    assert_eq!(calls.last().unwrap(), &("".to_string(), "".to_string()));
}

#[test]
fn test_clear_resets_only_the_date_filter() {
    let window = open_window();
    let calls = capture_selection(&window);
    window.set_start_date("2026-11-08".into());
    window.set_end_date("2026-11-12".into());
    window.invoke_calendar_popup_show();

    window.invoke_clear_selection();

    assert_eq!(window.get_start_date().as_str(), "");
    assert_eq!(window.get_end_date().as_str(), "");
    assert_eq!(window.get_calendar_label().as_str(), "Selecionar data");
    assert!(!window.get_calendar_popup_open());

    let calls = calls.lock().unwrap();
    assert_eq!(calls.last().unwrap(), &("".to_string(), "".to_string()));
}

#[test]
fn test_today_button_selects_current_day() {
    let window = open_window();
    window.invoke_calendar_popup_show();

    window.invoke_select_today();

    assert_eq!(window.get_start_date().as_str(), "2026-11-08");
    assert_eq!(window.get_end_date().as_str(), "2026-11-08");
    assert_eq!(window.get_calendar_label().as_str(), "08/11/2026");
    assert!(!window.get_calendar_popup_open());
}
