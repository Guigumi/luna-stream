use luna_stream_overlay::{
    OverlayAnimationStyle, OverlayAppearance, OverlaySpeed, OverlayTextSize,
};
use luna_stream_proto::{AudioDeviceEntry, HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_RECORD, HotkeyStatus};
use luna_stream_ui::config::{AudioCaptureProfile, ResolutionPreset, UiPreferences};
use luna_stream_ui::gallery::{GalleryItem, MediaKind};
use luna_stream_ui::{
    AppWindow, CalendarPopupTestWindow, apply_snapshot_to_window, handle_window_close_request,
    read_preferences_from_window, should_start_hidden,
    supervisor::{UiCommand, UiSnapshot},
};
use slint::{ComponentHandle, Model};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;

#[test]
fn headless_v2_navigation_settings_gallery_and_slint_attribution() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    assert_eq!(app.get_replay_hotkey_label().as_str(), "Alt + F5");
    assert_eq!(app.get_record_hotkey_label().as_str(), "Alt + F6");
    assert_eq!(app.get_pref_replay_hotkey().as_str(), "Alt + F5");
    assert_eq!(app.get_pref_record_hotkey().as_str(), "Alt + F6");

    // 1. Regra obrigatória ADR-0003: atribuição Slint presente e não vazia
    let attribution = app.get_slint_attribution();
    assert!(
        attribution
            .as_str()
            .contains("Interface construída com Slint"),
        "atribuição obrigatória da licença Royalty-Free 2.0 ausente: {attribution}"
    );

    // 2. Navegação de abas (0 = Home, 1 = Galeria, 2 = Ajustes)
    assert_eq!(app.get_active_tab(), 0);
    app.set_active_tab(1);
    assert_eq!(app.get_active_tab(), 1);
    app.set_active_tab(2);
    assert_eq!(app.get_active_tab(), 2);
    app.set_active_tab(0);
    assert_eq!(app.get_active_tab(), 0);

    // 3. Aplicação de snapshot v2
    let snap = UiSnapshot {
        daemon_connected: true,
        encoder_label: "vah264enc · GPU".into(),
        replay_active: true,
        replay_buffer_label: "0:24 / 0:30".into(),
        hotkeys: vec![
            HotkeyStatus {
                id: HOTKEY_SAVE_CLIP.into(),
                trigger: "ALT+F8".into(),
                bound: true,
            },
            HotkeyStatus {
                id: HOTKEY_TOGGLE_RECORD.into(),
                trigger: "ALT+F9".into(),
                bound: false,
            },
        ],
        confirming_delete_path: "/tmp/clip-confirm.mp4".into(),
        profile_summary_label: "1080p60 · 25.000 Kbps".into(),
        ..Default::default()
    };
    apply_snapshot_to_window(&app, &snap);

    assert!(app.get_replay_active());
    assert_eq!(app.get_replay_buffer_label().as_str(), "0:24 / 0:30");
    assert_eq!(app.get_encoder_label().as_str(), "vah264enc · GPU");
    assert_eq!(
        app.get_confirming_delete_path().as_str(),
        "/tmp/clip-confirm.mp4"
    );

    // Binds: label vem do status do daemon; bound=false sinaliza indisponível
    assert_eq!(app.get_replay_hotkey_label().as_str(), "Alt + F8");
    assert!(app.get_replay_hotkey_bound());
    assert!(!app.get_record_hotkey_bound());
    // Sem status para captura/janela: cai no padrão das preferências
    assert_eq!(app.get_capture_hotkey_label().as_str(), "Alt + F7");
    assert!(app.get_capture_hotkey_bound());
    assert_eq!(app.get_window_hotkey_label().as_str(), "Alt + F12");
    assert!(app.get_window_hotkey_bound());

    // 4. Preferências em Ajustes: valores livres, bitrate em Kbps, resolução e perfil de áudio
    app.set_pref_replay_duration_secs(90);
    app.set_pref_bitrate_kbps(25000);
    app.set_pref_fps(120);
    app.set_pref_resolution("1080p".into());
    app.set_pref_audio_profile("game_only".into());
    app.set_pref_format("mkv".into());
    app.set_pref_clip_duration_secs(45);

    let prefs = read_preferences_from_window(&app);
    assert_eq!(prefs.clip_duration_secs, 45);
    assert_eq!(prefs.replay_duration_secs, 90);
    assert_eq!(prefs.bitrate_kbps, 25000);
    assert_eq!(prefs.fps, 120);
    assert_eq!(prefs.resolution, ResolutionPreset::P1080);
    assert_eq!(prefs.audio_profile, AudioCaptureProfile::GameOnly);
    assert_eq!(prefs.format, luna_stream_proto::ContainerFormat::Mkv);
    // Somente jogo desativa microfone e chamadas
    assert!(!prefs.audio_mic);
    assert!(!prefs.audio_voice);

    // 5. Confirmação dupla na exclusão de mídia
    let requested = Rc::new(Mutex::new(String::new()));
    let req_clone = requested.clone();
    app.on_request_delete_media(move |path| {
        *req_clone.lock().unwrap() = path.to_string();
    });
    app.invoke_request_delete_media("/tmp/clip-target.mp4".into());
    assert_eq!(*requested.lock().unwrap(), "/tmp/clip-target.mp4");

    let confirmed = Rc::new(Mutex::new(String::new()));
    let conf_clone = confirmed.clone();
    app.on_confirm_delete_media(move |path| {
        *conf_clone.lock().unwrap() = path.to_string();
    });
    app.invoke_confirm_delete_media("/tmp/clip-target.mp4".into());
    assert_eq!(*confirmed.lock().unwrap(), "/tmp/clip-target.mp4");

    let cancelled = Rc::new(AtomicBool::new(false));
    let cancel_clone = cancelled.clone();
    app.on_cancel_delete_media(move || {
        cancel_clone.store(true, Ordering::SeqCst);
    });
    app.invoke_cancel_delete_media();
    assert!(cancelled.load(Ordering::SeqCst));

    // 6. Callback de ordenação e filtro na Galeria
    let sort_called = Rc::new(AtomicBool::new(false));
    let sort_flag = sort_called.clone();
    app.on_sort_changed(move |_f, _o| {
        sort_flag.store(true, Ordering::SeqCst);
    });
    app.invoke_sort_changed("size".into(), "asc".into());
    assert!(sort_called.load(Ordering::SeqCst));

    let filter_called = Rc::new(AtomicBool::new(false));
    let filter_flag = filter_called.clone();
    app.on_filter_changed(move |_k, _fmt, _d, _e| {
        filter_flag.store(true, Ordering::SeqCst);
    });
    app.invoke_filter_changed(
        "clip".into(),
        "mp4".into(),
        "2026-11-08".into(),
        "2026-11-12".into(),
    );
    assert!(filter_called.load(Ordering::SeqCst));
}

#[test]
fn open_settings_popout_and_refreshes_audio_devices() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    let refreshed = Rc::new(AtomicBool::new(false));
    let refreshed_callback = refreshed.clone();
    app.on_refresh_audio_devices(move || {
        refreshed_callback.store(true, Ordering::SeqCst);
    });

    app.invoke_open_settings_modal();

    assert!(app.get_settings_popout_open());
    assert!(refreshed.load(Ordering::SeqCst));
}

#[test]
fn settings_header_is_above_scrollable_content() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.set_settings_popout_open(true);
    app.window().set_size(slint::LogicalSize::new(920.0, 620.0));

    let header =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SettingsPopout::header")
            .next()
            .expect("header do popout de Ajustes não encontrado");
    let content = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "SettingsPopout::content-area",
    )
    .next()
    .expect("área rolável do popout de Ajustes não encontrada");

    assert!(
        header.absolute_position().y + header.size().height <= content.absolute_position().y,
        "o conteúdo do popout deve começar abaixo do header"
    );
}

#[test]
fn settings_popout_fits_minimum_window() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.set_settings_popout_open(true);
    app.window().set_size(slint::LogicalSize::new(820.0, 540.0));

    let card =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SettingsPopout::card")
            .next()
            .expect("card do popout de Ajustes não encontrado");
    let position = card.absolute_position();
    let size = card.size();

    assert!(position.x >= 0.0 && position.y >= 0.0);
    assert!(position.x + size.width <= 820.0);
    assert!(position.y + size.height <= 540.0);
}

#[test]
fn settings_popout_tabs_do_not_overlap() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.set_settings_popout_open(true);
    app.window().set_size(slint::LogicalSize::new(920.0, 620.0));

    let ids = [
        "SettingsPopout::tab-video",
        "SettingsPopout::tab-audio",
        "SettingsPopout::tab-hotkeys",
        "SettingsPopout::tab-general",
    ];
    let tabs: Vec<_> = ids
        .iter()
        .map(|id| {
            i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
                .next()
                .unwrap_or_else(|| panic!("aba não encontrada: {id}"))
        })
        .collect();

    for pair in tabs.windows(2) {
        let left = pair[0].absolute_position().x + pair[0].size().width;
        let right = pair[1].absolute_position().x;
        assert!(
            right > left,
            "as abas devem ter espaço entre os alvos de clique"
        );
    }
}

#[test]
fn settings_video_content_starts_close_to_heading() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.set_settings_popout_open(true);
    app.window().set_size(slint::LogicalSize::new(920.0, 620.0));

    let heading = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "SettingsVideoPanel::settings-section-title",
    )
    .next()
    .expect("título do painel Vídeo não encontrado");
    let first_row = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "SettingsVideoPanel::first-setting-row",
    )
    .next()
    .expect("primeira opção do painel Vídeo não encontrada");

    let gap = first_row.absolute_position().y - heading.absolute_position().y;
    assert!(
        gap < 80.0,
        "espaço excessivo entre título e opções: {gap}px"
    );
}

#[test]
fn home_cards_have_outer_spacing_and_fit_minimum_window() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.window().set_size(slint::LogicalSize::new(820.0, 540.0));

    let find_card = |id| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("card não encontrado: {id}"))
    };
    let replay = find_card("HomeTab::replay-card");
    let recording = find_card("HomeTab::recording-card");
    let recent = find_card("HomeTab::recent-captures-card");

    let replay_pos = replay.absolute_position();
    let replay_size = replay.size();
    let recording_pos = recording.absolute_position();
    let recent_pos = recent.absolute_position();
    let recent_size = recent.size();

    assert!(replay_pos.x >= 200.0, "a Home deve ter margem da sidebar");
    assert!(
        recording_pos.x - (replay_pos.x + replay_size.width) >= 12.0,
        "os cards de Replay e Gravação devem ter espaço entre si"
    );
    assert!(
        recent_pos.y > replay_pos.y + replay_size.height,
        "Capturas Recentes deve ficar abaixo dos cards superiores"
    );
    assert!(
        recent_pos.y + recent_size.height <= 540.0,
        "o card de capturas recentes deve caber na janela mínima"
    );
}

#[test]
fn settings_gear_aligns_with_sidebar_navigation() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.window().set_size(slint::LogicalSize::new(920.0, 620.0));

    let gear =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Configurações")
            .next()
            .expect("botão de Ajustes não encontrado");
    let gear_position = gear.absolute_position();

    assert!(
        (gear_position.x - 30.0).abs() <= 1.0,
        "o botão deve alinhar à coluna de texto da navegação (x=30), mas está em x={}",
        gear_position.x
    );

    let icon = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "AppWindow::settings-gear-icon",
    )
    .next()
    .expect("ícone da engrenagem não encontrado");
    let icon_position = icon.absolute_position();
    assert_eq!(icon.size().width, 18.0);
    assert_eq!(icon.size().height, 18.0);
    assert!((icon_position.x - gear_position.x - 9.0).abs() <= 1.0);
    assert!((icon_position.y - gear.absolute_position().y - 9.0).abs() <= 1.0);
}

#[test]
fn test_calendar_popup_filters_gallery() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    // Test the new filter-date property exists and works
    // Initially filter-date should be empty string (all dates)
    assert_eq!(app.get_filter_date().as_str(), "");

    // Set filter-date to a specific ISO date
    app.set_filter_date("2026-11-08".into());
    assert_eq!(app.get_filter_date().as_str(), "2026-11-08");
    app.set_filter_end_date("2026-11-12".into());
    assert_eq!(app.get_filter_end_date().as_str(), "2026-11-12");

    // O calendário escreve o rótulo localmente; snapshot não sobrescreve (ver teste dedicado).

    // Verify filter-changed callback is invoked with new signature (kind, format, start, end)
    let filter_called = Rc::new(AtomicBool::new(false));
    let filter_flag = filter_called.clone();
    app.on_filter_changed(move |_k, _fmt, _d, _e| {
        filter_flag.store(true, Ordering::SeqCst);
    });
    app.invoke_filter_changed(
        "all".into(),
        "all".into(),
        "2026-11-08".into(),
        "2026-11-12".into(),
    );
    assert!(filter_called.load(Ordering::SeqCst));

    // Clear filter (empty string = all dates)
    app.set_filter_date("".into());
    assert_eq!(app.get_filter_date().as_str(), "");
    app.set_filter_end_date("".into());
    assert_eq!(app.get_filter_end_date().as_str(), "");
}

/// Regressão: o snapshot ecoado pelo supervisor não pode reverter a seleção
/// de data feita pelo usuário no calendário.
#[test]
fn test_snapshot_does_not_overwrite_calendar_selection() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    app.set_filter_date("2026-11-20".into());
    app.set_filter_end_date("2026-11-20".into());
    app.set_display_date("20/11/2026".into());

    // Echo atrasado com o valor antigo chega depois de o usuário trocar a data.
    let snap = UiSnapshot {
        filter_date: "2026-11-10".into(),
        filter_end_date: "2026-11-10".into(),
        ..Default::default()
    };
    apply_snapshot_to_window(&app, &snap);

    assert_eq!(app.get_filter_date().as_str(), "2026-11-20");
    assert_eq!(app.get_filter_end_date().as_str(), "2026-11-20");
    assert_eq!(app.get_display_date().as_str(), "20/11/2026");
}

#[test]
fn test_select_today_resets_to_current_day() {
    i_slint_backend_testing::init_no_event_loop();
    let win = CalendarPopupTestWindow::new().unwrap();

    let fired = Rc::new(AtomicBool::new(false));
    let flag = fired.clone();
    win.on_date_selected(move |_s, _e| {
        flag.store(true, Ordering::SeqCst);
    });

    // "Hoje" do test window = 08/11/2026.
    win.invoke_select_day("2026-11-20".into(), "20/11/2026".into());
    assert_eq!(win.get_start_date().as_str(), "2026-11-20");

    win.invoke_select_today();
    assert_eq!(win.get_start_date().as_str(), "2026-11-08");
    assert_eq!(win.get_end_date().as_str(), "2026-11-08");
    assert_eq!(win.get_display_date().as_str(), "08/11/2026");
    assert!(fired.load(Ordering::SeqCst));
}

#[test]
fn close_and_minimized_safeguards_respect_tray_availability() {
    assert!(should_start_hidden(true, false, true));
    assert!(should_start_hidden(false, true, true));
    assert!(!should_start_hidden(true, true, false));

    let (tx, mut rx) = mpsc::unbounded_channel();
    let resp_with_tray = handle_window_close_request(true, &tx);
    assert!(matches!(
        resp_with_tray,
        slint::CloseRequestResponse::HideWindow
    ));
    assert!(matches!(
        rx.try_recv().unwrap(),
        UiCommand::WindowVisibilityChanged(false)
    ));

    let _resp_no_tray = handle_window_close_request(false, &tx);
    assert!(matches!(rx.try_recv().unwrap(), UiCommand::Quit));
}

#[test]
fn test_recent_items_capacity_and_dynamic_columns() {
    // 1. Valida capacidade do supervisor para até 6 itens recentes
    assert_eq!(
        luna_stream_ui::supervisor::RECENT_ITEMS_CAPACITY,
        6,
        "supervisor deve ter capacidade para até 6 itens recentes na Home"
    );

    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    let recent_items: Vec<luna_stream_ui::gallery::GalleryItem> = (0..6)
        .map(|i| luna_stream_ui::gallery::GalleryItem {
            path: format!("/tmp/clip-{i}.mp4").into(),
            file_name: format!("clip-{i}.mp4"),
            kind: luna_stream_ui::gallery::MediaKind::Clip,
            format: "mp4".into(),
            year: 2026,
            month: 11,
            day: 8,
            date_label: "08/11/2026 21:00".into(),
            size_bytes: 1024 * 1024 * (i as u64 + 1),
            size_label: format!("{} MB", i + 1),
            duration_ms: 30000,
            duration_label: "00:30".into(),
            title: format!("Clip {i}"),
            thumb_path: None,
            probed: true,
            sort_timestamp_ms: (1000 - i) as u128,
        })
        .collect();

    let snap = UiSnapshot {
        recent_items,
        ..Default::default()
    };
    apply_snapshot_to_window(&app, &snap);
    assert_eq!(app.get_recent_items().row_count(), 6);

    // 2. Lógica de cálculo de colunas dinâmicas (clamp entre 3 e 6)
    let calc_cols = |available_width: f32| -> i32 {
        let usable_grid_width = (available_width - 64.0) / 1.0;
        let cols = ((usable_grid_width + 14.0) / 234.0).floor() as i32;
        cols.clamp(3, 6)
    };

    // Janela 820px (min-width, available-width = 620px): 3 colunas
    assert_eq!(calc_cols(620.0), 3);
    // Janela 1024px (available-width = 824px): 3 colunas
    assert_eq!(calc_cols(824.0), 3);
    // Janela 1200px (available-width = 1000px): 4 colunas
    assert_eq!(calc_cols(1000.0), 4);
    // Janela 1440px (available-width = 1240px): 5 colunas
    assert_eq!(calc_cols(1240.0), 5);
    // Janela 1920px (available-width = 1720px): 6 colunas
    assert_eq!(calc_cols(1720.0), 6);
    // Janela UltraWide 2560px (available-width = 2360px): clamp em 6 colunas
    assert_eq!(calc_cols(2360.0), 6);
    // Largura mínima reduzida (ex: 400px): clamp inferior em 3 colunas
    assert_eq!(calc_cols(400.0), 3);
}

#[test]
fn recent_home_cards_fit_three_items_in_minimum_window() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    let recent_items = (0..3)
        .map(|i| luna_stream_ui::gallery::GalleryItem {
            path: format!("/tmp/clip-{i}.mp4").into(),
            file_name: format!("clip-{i}.mp4"),
            kind: luna_stream_ui::gallery::MediaKind::Clip,
            format: "mp4".into(),
            year: 2026,
            month: 11,
            day: 8,
            date_label: "08/11/2026".into(),
            size_bytes: 1024,
            size_label: "1 KB".into(),
            duration_ms: 1000,
            duration_label: "00:01".into(),
            title: format!("Clip {i}"),
            thumb_path: None,
            probed: true,
            sort_timestamp_ms: i as u128,
        })
        .collect();
    apply_snapshot_to_window(
        &app,
        &UiSnapshot {
            recent_items,
            ..Default::default()
        },
    );
    app.window().set_size(slint::LogicalSize::new(820.0, 540.0));

    let viewport = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "HomeTab::recent-items-viewport",
    )
    .next()
    .expect("viewport de capturas recentes não encontrado");
    let content = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "HomeTab::recent-items-layout",
    )
    .next()
    .expect("conteúdo de capturas recentes não encontrado");
    assert!(
        content.size().width <= viewport.size().width,
        "três cards devem caber sem corte: conteúdo={} viewport={}",
        content.size().width,
        viewport.size().width
    );
}

#[test]
fn test_calendar_integration_filter_gallery() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    // Create test gallery items with different dates
    let items: Vec<GalleryItem> = vec![
        GalleryItem {
            path: "/tmp/clip-2026-11-08.mp4".into(),
            file_name: "clip-2026-11-08.mp4".into(),
            kind: MediaKind::Clip,
            format: "mp4".into(),
            year: 2026,
            month: 11,
            day: 8,
            date_label: "08/11/2026 10:00".into(),
            size_bytes: 1024 * 1024 * 10,
            size_label: "10 MB".into(),
            duration_ms: 30000,
            duration_label: "00:30".into(),
            title: "Clip Nov 8".into(),
            thumb_path: None,
            probed: true,
            sort_timestamp_ms: 1000,
        },
        GalleryItem {
            path: "/tmp/clip-2026-11-09.mp4".into(),
            file_name: "clip-2026-11-09.mp4".into(),
            kind: MediaKind::Clip,
            format: "mp4".into(),
            year: 2026,
            month: 11,
            day: 9,
            date_label: "09/11/2026 10:00".into(),
            size_bytes: 1024 * 1024 * 20,
            size_label: "20 MB".into(),
            duration_ms: 60000,
            duration_label: "01:00".into(),
            title: "Clip Nov 9".into(),
            thumb_path: None,
            probed: true,
            sort_timestamp_ms: 2000,
        },
        GalleryItem {
            path: "/tmp/clip-2026-10-15.mp4".into(),
            file_name: "clip-2026-10-15.mp4".into(),
            kind: MediaKind::Recording,
            format: "mkv".into(),
            year: 2026,
            month: 10,
            day: 15,
            date_label: "15/10/2026 10:00".into(),
            size_bytes: 1024 * 1024 * 50,
            size_label: "50 MB".into(),
            duration_ms: 120000,
            duration_label: "02:00".into(),
            title: "Recording Oct 15".into(),
            thumb_path: None,
            probed: true,
            sort_timestamp_ms: 500,
        },
    ];

    // Apply snapshot with items
    let snap = UiSnapshot {
        gallery_items: items.clone(),
        recent_items: items.clone(),
        ..Default::default()
    };
    apply_snapshot_to_window(&app, &snap);

    // Verify all 3 items are shown initially (no filter)
    assert_eq!(app.get_gallery_items().row_count(), 3);

    // Set filter-date to 2026-11-08 via CalendarPopup integration
    // The GalleryTab's CalendarPopup sets filter-date and invokes filter-changed
    app.set_filter_date("2026-11-08".into());
    app.set_filter_end_date("2026-11-08".into());
    assert_eq!(app.get_filter_date().as_str(), "2026-11-08");
    assert_eq!(app.get_filter_end_date().as_str(), "2026-11-08");

    // Verify filter-changed callback is invoked with the date and range end
    let filter_called = Rc::new(AtomicBool::new(false));
    let filter_flag = filter_called.clone();
    app.on_filter_changed(move |kind, format, date, end_date| {
        assert_eq!(kind.as_str(), "all");
        assert_eq!(format.as_str(), "all");
        assert_eq!(date.as_str(), "2026-11-08");
        assert_eq!(end_date.as_str(), "2026-11-08");
        filter_flag.store(true, Ordering::SeqCst);
    });
    app.invoke_filter_changed(
        "all".into(),
        "all".into(),
        "2026-11-08".into(),
        "2026-11-08".into(),
    );
    assert!(filter_called.load(Ordering::SeqCst));

    // The actual filtering logic runs in the supervisor/backend.
    // Here we verify the UI correctly passes the filter-date through the callback chain.

    // Clear filter
    app.set_filter_date("".into());
    app.set_filter_end_date("".into());
    assert_eq!(app.get_filter_date().as_str(), "");
    assert_eq!(app.get_filter_end_date().as_str(), "");

    // Verify filter-changed called with empty date
    let filter_cleared = Rc::new(AtomicBool::new(false));
    let clear_flag = filter_cleared.clone();
    app.on_filter_changed(move |_k, _f, date, end_date| {
        assert_eq!(date.as_str(), "");
        assert_eq!(end_date.as_str(), "");
        clear_flag.store(true, Ordering::SeqCst);
    });
    app.invoke_filter_changed("all".into(), "all".into(), "".into(), "".into());
    assert!(filter_cleared.load(Ordering::SeqCst));
}

/// Regressão: a lista da galeria não pode ultrapassar a largura mínima da janela.
#[test]
fn test_gallery_list_fits_minimum_window_with_many_items() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    // Muitos itens mantêm um viewport rolável sem forçar largura extra.
    let items: Vec<GalleryItem> = (0..60)
        .map(|i| GalleryItem {
            path: format!("/tmp/clip-{i}.mp4").into(),
            file_name: format!("clip-{i}.mp4"),
            kind: MediaKind::Clip,
            format: "mp4".into(),
            year: 2026,
            month: 11,
            day: 9,
            date_label: "09/11/2026 10:00".into(),
            size_bytes: 1024 * 1024,
            size_label: "1 MB".into(),
            duration_ms: 30000,
            duration_label: "00:30".into(),
            title: format!("Clip {i}"),
            thumb_path: None,
            probed: true,
            sort_timestamp_ms: 1000 + i as u128,
        })
        .collect();

    let snap = UiSnapshot {
        gallery_items: items,
        ..Default::default()
    };
    apply_snapshot_to_window(&app, &snap);
    app.set_active_tab(1);
    // O backend headless cria a janela em 800x600, abaixo do min-width (820px)
    // declarado pela app. Usa o preferred-size real para medir o layout valido.
    app.window().set_size(slint::LogicalSize::new(820.0, 620.0));

    let mut list =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "ListView");
    let list = list.next().expect("ListView da galeria nao encontrado");

    let list_size = list.size();
    let list_pos = list.absolute_position();
    let win = app.window().size();
    let win_h = win.height as f32;
    let win_w = win.width as f32;

    assert!(
        list_size.height <= win_h,
        "a lista da galeria excede a altura da janela: {}px > {}px",
        list_size.height,
        win_h
    );
    assert!(
        list_pos.x + list_size.width <= win_w + 1.0,
        "a lista da galeria excede a largura da janela: {}px > {}px",
        list_pos.x + list_size.width,
        win_w
    );
}

#[test]
fn gallery_sorting_controls_are_above_results() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    apply_snapshot_to_window(
        &app,
        &UiSnapshot {
            gallery_items: vec![GalleryItem {
                path: "/tmp/clip.mp4".into(),
                file_name: "clip.mp4".into(),
                kind: MediaKind::Clip,
                format: "mp4".into(),
                year: 2026,
                month: 11,
                day: 19,
                date_label: "19/11/2026".into(),
                size_bytes: 1024,
                size_label: "1 KB".into(),
                duration_ms: 1_000,
                duration_label: "00:01".into(),
                title: "Clip".into(),
                thumb_path: None,
                probed: true,
                sort_timestamp_ms: 1,
            }],
            ..Default::default()
        },
    );
    app.set_active_tab(1);
    app.window().set_size(slint::LogicalSize::new(820.0, 540.0));

    let sort = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "GalleryTab::sort-controls",
    )
    .next()
    .expect("controles de ordenação não encontrados");
    let list = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "ListView")
        .next()
        .expect("lista de resultados não encontrada");

    assert!(
        sort.absolute_position().y + sort.size().height <= list.absolute_position().y,
        "ordenar deve ficar acima dos resultados"
    );
}

#[test]
fn gallery_sort_label_and_chips_share_vertical_center() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.set_active_tab(1);
    app.window().set_size(slint::LogicalSize::new(820.0, 540.0));

    let center_y = |id: &str| {
        let el = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("elemento {id} não encontrado"));
        el.absolute_position().y + el.size().height / 2.0
    };

    let label_y = center_y("GalleryTab::sort-label");
    let chip_y = center_y("GalleryTab::recent-sort-chip");
    assert!(
        (label_y - chip_y).abs() <= 1.0,
        "rótulo e chips devem estar no mesmo eixo vertical: rótulo={label_y} chip={chip_y}"
    );
}

#[test]
fn settings_popout_content_is_scrollable() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();
    app.set_settings_popout_open(true);
    // Janela mínima: o conteúdo do painel passa do viewport, exigindo rolagem.
    app.window().set_size(slint::LogicalSize::new(820.0, 540.0));

    let wrapper = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "SettingsPopout::content-wrapper",
    )
    .next()
    .expect("wrapper de conteúdo do popout não encontrado");
    let area = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "SettingsPopout::content-area",
    )
    .next()
    .expect("área rolável do popout não encontrada");

    assert!(
        wrapper.size().height > 0.0,
        "o conteúdo do popout precisa de altura calculada"
    );
    assert!(
        wrapper.size().height > area.size().height,
        "o conteúdo deve exceder o viewport para existir rolagem: conteúdo={} viewport={}",
        wrapper.size().height,
        area.size().height
    );
}

/// Valida o mapeamento bidirecional da aparência da HUD entre preferências e Slint.
#[test]
fn overlay_appearance_maps_between_preferences_and_slint() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    let appearance = OverlayAppearance {
        speed: OverlaySpeed::Slow,
        text_size: OverlayTextSize::Large,
        animation_enabled: true,
        animation_style: OverlayAnimationStyle::Fade,
    };
    apply_snapshot_to_window(
        &app,
        &UiSnapshot {
            prefs: UiPreferences {
                overlay_appearance: appearance,
                ..Default::default()
            },
            ..Default::default()
        },
    );

    assert_eq!(app.get_pref_overlay_speed().as_str(), "slow");
    assert_eq!(app.get_pref_overlay_text_size().as_str(), "large");
    assert!(app.get_pref_overlay_animation_enabled());
    assert_eq!(app.get_pref_overlay_animation_style().as_str(), "fade");

    app.set_pref_overlay_speed("fast".into());
    app.set_pref_overlay_text_size("small".into());
    app.set_pref_overlay_animation_enabled(false);
    app.set_pref_overlay_animation_style("slide".into());

    let prefs = read_preferences_from_window(&app);
    assert_eq!(
        prefs.overlay_appearance,
        OverlayAppearance {
            speed: OverlaySpeed::Fast,
            text_size: OverlayTextSize::Small,
            animation_enabled: false,
            animation_style: OverlayAnimationStyle::Slide,
        }
    );
}

#[test]
fn noise_suppression_preference_roundtrip() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    // UI → prefs: o valor do chip vira enum
    app.set_pref_noise_suppression("good".into());
    let prefs = read_preferences_from_window(&app);
    assert_eq!(
        prefs.noise_suppression,
        luna_stream_proto::NoiseSuppression::Good
    );

    // prefs → UI: o snapshot vira valor do chip
    let mut snap = UiSnapshot::default();
    snap.prefs.noise_suppression = luna_stream_proto::NoiseSuppression::Light;
    apply_snapshot_to_window(&app, &snap);
    assert_eq!(app.get_pref_noise_suppression().as_str(), "light");
}

/// Regression: os seletores de dispositivo precisam receber os rótulos reais
/// (antes só "Padrão do Sistema" aparecia) e o mic precisa da opção "Desativar".
#[test]
fn audio_device_selectors_populate_labels_and_mic_off_option() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().unwrap();

    let snap = UiSnapshot {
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
        prefs: UiPreferences {
            mic_device: "mic-b".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    apply_snapshot_to_window(&app, &snap);

    // Saída: rótulo do dispositivo presente
    assert_eq!(app.get_audio_output_labels().row_count(), 1);
    assert_eq!(
        app.get_audio_output_labels().row_data(0).unwrap().as_str(),
        "Fone"
    );

    // Mic: rótulos dos dispositivos + "Desativar microfone" no fim
    let labels = app.get_audio_input_labels();
    assert_eq!(labels.row_count(), 3);
    assert_eq!(labels.row_data(0).unwrap().as_str(), "Mic A");
    assert_eq!(labels.row_data(1).unwrap().as_str(), "Mic B");
    assert_eq!(labels.row_data(2).unwrap().as_str(), "Desativar microfone");

    // Índice restaurado a partir de mic_device (0 = Padrão; mic-b é o 2º item)
    assert_eq!(app.get_pref_mic_device_index(), 2);

    // mic_device "off" → índice da opção "Desativar" e audio_mic=false
    let mut off = snap.clone();
    off.prefs.mic_device = "off".into();
    apply_snapshot_to_window(&app, &off);
    assert_eq!(app.get_pref_mic_device_index(), 3);
    let prefs = read_preferences_from_window(&app);
    assert!(!prefs.audio_mic);
    assert_eq!(prefs.mic_device, "off");
}
