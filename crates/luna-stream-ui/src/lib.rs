slint::include_modules!();

use luna_stream_overlay::{
    OverlayAnimationStyle, OverlayAppearance, OverlaySpeed, OverlayTextSize,
};
use luna_stream_proto::{
    ContainerFormat, HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE, HOTKEY_TOGGLE_PAUSE_RECORD,
    HOTKEY_TOGGLE_RECORD, HOTKEY_TOGGLE_WINDOW, NoiseSuppression,
};
use slint::VecModel;
use std::rc::Rc;
use tokio::sync::mpsc;

use crate::config::{
    AUDIO_DEVICE_DEFAULT, AUDIO_DEVICE_OFF, AudioCaptureProfile, ResolutionPreset, UiPreferences,
};
use crate::gallery::GalleryItem;
use crate::keybind::format_hotkey_label;
use crate::supervisor::{UiCommand, UiSnapshot};

pub mod config;
pub mod gallery;
pub mod keybind;
pub mod overlay;
pub mod single_instance;
pub mod supervisor;
pub mod theme;
pub mod tray;

fn to_ui_media_item(item: &GalleryItem) -> UiMediaItem {
    let (thumbnail, has_thumbnail) = if let Some(thumb_path) = &item.thumb_path {
        match slint::Image::load_from_path(thumb_path) {
            Ok(img) => (img, true),
            Err(_) => (slint::Image::default(), false),
        }
    } else {
        (slint::Image::default(), false)
    };

    UiMediaItem {
        path: item.path.to_string_lossy().to_string().into(),
        title: item.title.as_str().into(),
        is_clip: item.kind == crate::gallery::MediaKind::Clip,
        kind_label: item.kind.label().into(),
        format_label: item.format.to_ascii_uppercase().into(),
        date_label: item.date_label.as_str().into(),
        size_label: item.size_label.as_str().into(),
        duration_label: item.duration_label.as_str().into(),
        thumbnail,
        has_thumbnail,
    }
}

/// Índice do seletor (0 = "Padrão do Sistema") para um dispositivo salvo.
fn device_index(current: &str, ids: &[String]) -> i32 {
    if current.is_empty() || current == AUDIO_DEVICE_DEFAULT {
        0
    } else {
        ids.iter()
            .position(|id| id == current)
            .map(|p| p as i32 + 1)
            .unwrap_or(0)
    }
}

/// Aplica um snapshot do Supervisor aos estados e propriedades da janela Slint.
pub fn apply_snapshot_to_window(window: &AppWindow, snap: &UiSnapshot) {
    window.set_daemon_connected(snap.daemon_connected);
    window.set_encoder_label(snap.encoder_label.as_str().into());
    window.set_error_banner(snap.error_banner.as_str().into());
    window.set_hotkey_conflict_bind_id(snap.hotkey_conflict_bind_id.as_str().into());
    window.set_profile_summary_label(snap.profile_summary_label.as_str().into());

    window.set_replay_active(snap.replay_active);
    window.set_replay_buffer_label(snap.replay_buffer_label.as_str().into());
    // Label/bound de cada bind: usa o trigger real do daemon quando registrado;
    // sem status (daemon desconectado), mostra o configurado sem alerta
    let bind_ui = |id: &str, requested: &str| match snap.hotkeys.iter().find(|b| b.id == id) {
        Some(st) if st.bound => (
            format_hotkey_label(if st.trigger.is_empty() {
                requested
            } else {
                &st.trigger
            }),
            true,
        ),
        Some(_) => (format_hotkey_label(requested), false),
        None => (format_hotkey_label(requested), true),
    };
    let (rep_label, rep_bound) = bind_ui(HOTKEY_SAVE_CLIP, &snap.prefs.replay_hotkey);
    window.set_replay_hotkey_label(rep_label.as_str().into());
    window.set_pref_replay_hotkey(rep_label.as_str().into());
    window.set_replay_hotkey_bound(rep_bound);
    let (rec_label, rec_bound) = bind_ui(HOTKEY_TOGGLE_RECORD, &snap.prefs.record_hotkey);
    window.set_record_hotkey_label(rec_label.as_str().into());
    window.set_pref_record_hotkey(rec_label.as_str().into());
    window.set_record_hotkey_bound(rec_bound);
    let (pause_label, pause_bound) = bind_ui(HOTKEY_TOGGLE_PAUSE_RECORD, &snap.prefs.pause_hotkey);
    window.set_pause_hotkey_label(pause_label.as_str().into());
    window.set_pref_pause_hotkey(pause_label.as_str().into());
    window.set_pause_hotkey_bound(pause_bound);
    let (cap_label, cap_bound) = bind_ui(HOTKEY_TOGGLE_CAPTURE, &snap.prefs.capture_hotkey);
    window.set_capture_hotkey_label(cap_label.as_str().into());
    window.set_capture_hotkey_bound(cap_bound);
    let (win_label, win_bound) = bind_ui(HOTKEY_TOGGLE_WINDOW, &snap.prefs.window_hotkey);
    window.set_window_hotkey_label(win_label.as_str().into());
    window.set_window_hotkey_bound(win_bound);
    window.set_pref_clip_duration_secs(snap.prefs.clip_duration_secs as i32);
    window.set_can_save_clip(snap.can_save_clip);
    window.set_saving_clip(snap.saving_clip);
    window.set_last_saved_label(snap.last_saved_label.as_str().into());

    window.set_recording(snap.recording);
    window.set_record_paused(snap.record_paused);
    window.set_record_status_label(snap.record_status_label.as_str().into());
    window.set_shared_session(snap.shared_session);
    window.set_restart_hint(snap.restart_hint.as_str().into());

    window.set_confirming_delete_path(snap.confirming_delete_path.as_str().into());

    // Data atual para o calendário
    window.set_current_year(snap.current_year);
    window.set_current_month(snap.current_month as i32);
    window.set_current_day(snap.current_day as i32);

    // Mídias recentes da Home (até 3 itens)
    let recent_ui: Vec<UiMediaItem> = snap.recent_items.iter().map(to_ui_media_item).collect();
    window.set_recent_items(Rc::new(VecModel::from(recent_ui)).into());

    // Mídias da Galeria completa com filtros aplicados
    let gallery_ui: Vec<UiMediaItem> = snap.gallery_items.iter().map(to_ui_media_item).collect();
    window.set_gallery_items(Rc::new(VecModel::from(gallery_ui)).into());

    let years: Vec<slint::SharedString> = snap
        .facets
        .years
        .iter()
        .map(|y| y.as_str().into())
        .collect();
    window.set_facet_years(Rc::new(VecModel::from(years)).into());

    // Dispositivos de Áudio
    let out_devices: Vec<UiDeviceOption> = snap
        .audio_outputs
        .iter()
        .map(|d| UiDeviceOption {
            id: d.id.as_str().into(),
            label: d.label.as_str().into(),
        })
        .collect();
    window.set_audio_outputs(Rc::new(VecModel::from(out_devices)).into());
    let out_labels: Vec<slint::SharedString> = snap
        .audio_outputs
        .iter()
        .map(|d| d.label.as_str().into())
        .collect();
    window.set_audio_output_labels(Rc::new(VecModel::from(out_labels)).into());

    let in_devices: Vec<UiDeviceOption> = snap
        .audio_inputs
        .iter()
        .map(|d| UiDeviceOption {
            id: d.id.as_str().into(),
            label: d.label.as_str().into(),
        })
        .collect();
    window.set_audio_inputs(Rc::new(VecModel::from(in_devices)).into());
    // O seletor de mic acrescenta "Desativar microfone" como última opção.
    let mut in_labels: Vec<slint::SharedString> = snap
        .audio_inputs
        .iter()
        .map(|d| d.label.as_str().into())
        .collect();
    in_labels.push("Desativar microfone".into());
    window.set_audio_input_labels(Rc::new(VecModel::from(in_labels)).into());

    // Índice selecionado dos seletores, derivado das prefs (0 = Padrão do Sistema)
    let out_ids: Vec<String> = snap.audio_outputs.iter().map(|d| d.id.clone()).collect();
    let in_ids: Vec<String> = snap.audio_inputs.iter().map(|d| d.id.clone()).collect();
    window.set_pref_output_device_index(device_index(&snap.prefs.output_device, &out_ids));
    window.set_pref_mic_device_index(if snap.prefs.mic_device == AUDIO_DEVICE_OFF {
        in_ids.len() as i32 + 1
    } else {
        device_index(&snap.prefs.mic_device, &in_ids)
    });

    // Preferências em Ajustes
    window.set_pref_replay_duration_secs(snap.prefs.replay_duration_secs as i32);
    window.set_pref_replay_ram_mb(snap.prefs.replay_max_ram_mb as i32);
    window.set_pref_bitrate_kbps(snap.prefs.bitrate_kbps as i32);
    window.set_pref_fps(snap.prefs.fps as i32);

    let res_str = match snap.prefs.resolution {
        ResolutionPreset::Native => "native",
        ResolutionPreset::P1440 => "1440p",
        ResolutionPreset::P1080 => "1080p",
        ResolutionPreset::P720 => "720p",
    };
    window.set_pref_resolution(res_str.into());
    window.set_pref_format(snap.prefs.format.extension().into());

    let profile_str = match snap.prefs.audio_profile {
        AudioCaptureProfile::GameOnly => "game_only",
        AudioCaptureProfile::SystemAndMic => "system",
    };
    window.set_pref_audio_profile(profile_str.into());
    window.set_pref_audio_game(snap.prefs.audio_game);
    window.set_pref_audio_voice(snap.prefs.audio_voice);
    let ns_str = match snap.prefs.noise_suppression {
        NoiseSuppression::Off => "off",
        NoiseSuppression::Light => "light",
        NoiseSuppression::Good => "good",
    };
    window.set_pref_noise_suppression(ns_str.into());
    window.set_pref_output_device(snap.prefs.output_device.as_str().into());
    window.set_pref_mic_device(snap.prefs.mic_device.as_str().into());
    window.set_pref_clear_after_save(snap.prefs.clear_after_save);
    window.set_pref_start_minimized(snap.prefs.start_minimized);
    window.set_pref_overlay_enabled(snap.prefs.overlay_enabled);
    let overlay = snap.prefs.overlay_appearance;
    let overlay_speed = match overlay.speed {
        OverlaySpeed::Fast => "fast",
        OverlaySpeed::Normal => "normal",
        OverlaySpeed::Slow => "slow",
    };
    let overlay_text_size = match overlay.text_size {
        OverlayTextSize::Small => "small",
        OverlayTextSize::Normal => "normal",
        OverlayTextSize::Large => "large",
    };
    let overlay_animation_style = match overlay.animation_style {
        OverlayAnimationStyle::Slide => "slide",
        OverlayAnimationStyle::Fade => "fade",
    };
    window.set_pref_overlay_speed(overlay_speed.into());
    window.set_pref_overlay_text_size(overlay_text_size.into());
    window.set_pref_overlay_animation_enabled(overlay.animation_enabled);
    window.set_pref_overlay_animation_style(overlay_animation_style.into());

    // Limites de Hardware da máquina
    if snap.caps.max_replay_secs > 0 {
        window.set_cap_max_replay_secs(snap.caps.max_replay_secs as i32);
    }
    if snap.caps.min_bitrate_kbps > 0 {
        window.set_cap_min_bitrate_kbps(snap.caps.min_bitrate_kbps as i32);
    }
    if snap.caps.max_bitrate_kbps > 0 {
        window.set_cap_max_bitrate_kbps(snap.caps.max_bitrate_kbps as i32);
    }
    if snap.caps.min_fps > 0 {
        window.set_cap_min_fps(snap.caps.min_fps as i32);
    }
    if snap.caps.max_fps > 0 {
        window.set_cap_max_fps(snap.caps.max_fps as i32);
    }
    if snap.caps.max_buffer_ram_mb > 0 {
        window.set_cap_max_ram_mb(snap.caps.max_buffer_ram_mb as i32);
    }
}

/// Extrai as preferências selecionadas na interface do usuário.
pub fn read_preferences_from_window(window: &AppWindow) -> UiPreferences {
    let fmt_str = window.get_pref_format();
    let format = if fmt_str.as_str() == "mkv" {
        ContainerFormat::Mkv
    } else {
        ContainerFormat::Mp4
    };

    let res_str = window.get_pref_resolution();
    let resolution = match res_str.as_str() {
        "1440p" => ResolutionPreset::P1440,
        "1080p" => ResolutionPreset::P1080,
        "720p" => ResolutionPreset::P720,
        _ => ResolutionPreset::Native,
    };

    let profile_str = window.get_pref_audio_profile();
    let audio_profile = match profile_str.as_str() {
        "game_only" => AudioCaptureProfile::GameOnly,
        _ => AudioCaptureProfile::SystemAndMic,
    };

    let (audio_mic, audio_voice, mic_device) = match audio_profile {
        AudioCaptureProfile::GameOnly => (false, false, String::new()),
        AudioCaptureProfile::SystemAndMic => {
            let mic = window.get_pref_mic_device().to_string();
            (mic != AUDIO_DEVICE_OFF, true, mic)
        }
    };

    let noise_suppression = match window.get_pref_noise_suppression().as_str() {
        "light" => NoiseSuppression::Light,
        "good" => NoiseSuppression::Good,
        _ => NoiseSuppression::Off,
    };

    let output_device = window.get_pref_output_device().to_string();

    let overlay_appearance = OverlayAppearance {
        speed: match window.get_pref_overlay_speed().as_str() {
            "fast" => OverlaySpeed::Fast,
            "slow" => OverlaySpeed::Slow,
            _ => OverlaySpeed::Normal,
        },
        text_size: match window.get_pref_overlay_text_size().as_str() {
            "small" => OverlayTextSize::Small,
            "large" => OverlayTextSize::Large,
            _ => OverlayTextSize::Normal,
        },
        animation_enabled: window.get_pref_overlay_animation_enabled(),
        animation_style: match window.get_pref_overlay_animation_style().as_str() {
            "fade" => OverlayAnimationStyle::Fade,
            _ => OverlayAnimationStyle::Slide,
        },
    };

    UiPreferences {
        replay_duration_secs: window.get_pref_replay_duration_secs() as u32,
        replay_max_ram_mb: window.get_pref_replay_ram_mb() as u32,
        format,
        resolution,
        bitrate_kbps: window.get_pref_bitrate_kbps() as u32,
        fps: window.get_pref_fps() as u32,
        audio_profile,
        audio_game: true,
        audio_mic,
        audio_voice,
        mic_device,
        output_device,
        noise_suppression,
        clear_after_save: window.get_pref_clear_after_save(),
        clip_duration_secs: window.get_pref_clip_duration_secs() as u32,
        start_minimized: window.get_pref_start_minimized(),
        overlay_enabled: window.get_pref_overlay_enabled(),
        overlay_appearance,
        ..Default::default()
    }
}

/// Trata a solicitação de fechamento da janela:
/// Se a bandeja estiver ativa, oculta para a bandeja. Se não houver bandeja no ambiente,
/// encerra a aplicação com segurança para não prender processo órfão invisível.
pub fn handle_window_close_request(
    tray_available: bool,
    cmd_tx: &mpsc::UnboundedSender<UiCommand>,
) -> slint::CloseRequestResponse {
    if tray_available {
        let _ = cmd_tx.send(UiCommand::WindowVisibilityChanged(false));
        slint::CloseRequestResponse::HideWindow
    } else {
        let _ = cmd_tx.send(UiCommand::Quit);
        slint::CloseRequestResponse::HideWindow
    }
}

/// Determina se a aplicação deve iniciar com a janela oculta.
pub fn should_start_hidden(
    cli_minimized: bool,
    pref_start_minimized: bool,
    tray_available: bool,
) -> bool {
    (cli_minimized || pref_start_minimized) && tray_available
}
