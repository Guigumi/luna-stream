//! Supervisor em segundo plano para ciclo de vida do motor, polling adaptativo e IPC.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use chrono::Datelike;
use luna_stream_proto::{
    AudioDeviceEntry, AudioDevicesResult, EncoderListResult, HotkeyStatus, HotkeysConfigureResult,
    MediaInspectResult, RecordStatusResult, ReplayStatusResult, SystemCapabilitiesResult, methods,
    paths,
};
use luna_streamctl::client::{ClientError, call};
#[cfg(unix)]
use nix::sys::signal::{Signal, kill};
#[cfg(unix)]
use nix::unistd::Pid;
use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::config::{HOTKEY_IDS, UiPreferences};
use crate::gallery::{GalleryFilter, GalleryItem, GalleryManager, GallerySortField, SortOrder};
use crate::keybind::{format_hotkey_label, validate_hotkey};
use crate::overlay::{OverlayEvent, OverlayKind};
use crate::tray::{TrayController, TrayState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UiCommand {
    ShowWindow,
    WindowVisibilityChanged(bool),
    ToggleReplay,
    SaveClip,
    ToggleRecord,
    TogglePauseRecord,
    UpdatePreferences(UiPreferences),
    CaptureHotkey {
        bind_id: String,
        trigger: String,
    },
    ResetDefaultHotkeys,
    RefreshAudioDevices,
    RefreshGallery,
    UpdateGalleryFilter(GalleryFilter),
    UpdateGallerySort {
        field: GallerySortField,
        order: SortOrder,
    },
    RequestDeleteMedia(PathBuf),
    CancelDeleteMedia,
    ConfirmDeleteMedia(PathBuf),
    OpenMedia(PathBuf),
    OpenCapturesDir,
    DismissError,
    // Erro da própria interface (ex.: falha ao spawnar o processo UI); vira banner
    UiError(String),
    Quit,

    // Evento de overlay recebido do socket IPC (atalho global, etc.)
    OverlayEvent(crate::overlay::OverlayEvent),

    // Retrocompatibilidade (enviado pela bandeja)
    OpenClipsDir,
}

/// Limite de itens recentes exibidos na aba Home.
pub const RECENT_ITEMS_CAPACITY: usize = 6;

/// Timeout de toda chamada RPC feita pelo supervisor: se o daemon aceitar a
/// conexão mas não responder, a UI não trava indefinidamente.
const RPC_CALL_TIMEOUT: Duration = Duration::from_secs(3);

async fn call_poll(
    socket_path: &Path,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, ClientError> {
    // configure e o primeiro start podem esperar clique do usuário em diálogo do portal
    let limit = match method {
        methods::HOTKEYS_CONFIGURE => Duration::from_secs(130),
        methods::RECORD_START | methods::REPLAY_START => Duration::from_secs(60),
        _ => RPC_CALL_TIMEOUT,
    };
    match tokio::time::timeout(limit, call(socket_path, method, params)).await {
        Ok(res) => res,
        Err(_) => Err(ClientError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "timeout aguardando resposta do daemon",
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UiSnapshot {
    pub daemon_connected: bool,
    pub encoder_label: String,
    pub replay_active: bool,
    pub replay_buffer_label: String,
    pub hotkeys: Vec<HotkeyStatus>,
    pub can_save_clip: bool,
    pub saving_clip: bool,
    pub last_saved_label: String,
    pub recording: bool,
    pub record_paused: bool,
    pub record_status_label: String,
    pub error_banner: String,
    pub hotkey_conflict_bind_id: String,
    pub prefs: UiPreferences,
    #[serde(default)]
    pub prefs_revision: u64,

    // v2
    pub caps: SystemCapabilitiesResult,
    pub audio_inputs: Vec<AudioDeviceEntry>,
    pub audio_outputs: Vec<AudioDeviceEntry>,
    pub gallery_items: Vec<GalleryItem>,
    pub recent_items: Vec<GalleryItem>,
    pub filter_date: String,
    pub filter_end_date: String,
    pub sort_field: GallerySortField,
    pub sort_order: SortOrder,
    pub confirming_delete_path: String,
    pub profile_summary_label: String,
    // Data atual para o calendário
    pub current_year: i32,
    pub current_month: u32,
    pub current_day: u32,
}

#[derive(Default)]
struct ErrorBannerTracker {
    generation: u64,
    hotkey_generation: Option<u64>,
}

fn set_error_banner(snapshot: &mut UiSnapshot, tracker: &mut ErrorBannerTracker, message: String) {
    tracker.generation = tracker.generation.wrapping_add(1);
    tracker.hotkey_generation = None;
    snapshot.error_banner = message;
}

fn set_hotkey_error_banner(
    snapshot: &mut UiSnapshot,
    tracker: &mut ErrorBannerTracker,
    message: String,
) {
    tracker.generation = tracker.generation.wrapping_add(1);
    tracker.hotkey_generation = Some(tracker.generation);
    snapshot.error_banner = message;
}

fn clear_error_banner(snapshot: &mut UiSnapshot, tracker: &mut ErrorBannerTracker) {
    tracker.generation = tracker.generation.wrapping_add(1);
    tracker.hotkey_generation = None;
    snapshot.error_banner.clear();
}

/// Guarda o estado real das binds reportado pelo daemon e avisa se algo não registrou.
fn apply_hotkeys_result(
    snapshot: &mut UiSnapshot,
    res: serde_json::Value,
    banner_tracker: &mut ErrorBannerTracker,
) {
    if let Ok(hk) = serde_json::from_value::<HotkeysConfigureResult>(res) {
        snapshot.hotkeys = hk.bindings;
        if snapshot.hotkeys.iter().any(|b| !b.bound) {
            let message = "Um ou mais atalhos não puderam ser registrados no sistema.".to_string();
            set_hotkey_error_banner(snapshot, banner_tracker, message);
        } else if banner_tracker.hotkey_generation == Some(banner_tracker.generation) {
            clear_error_banner(snapshot, banner_tracker);
        } else {
            banner_tracker.hotkey_generation = None;
        }
    }
}

/// Traduz erros de transporte e códigos RPC do motor para mensagens claras em pt-BR.
pub fn format_rpc_error_pt_br(err: &ClientError) -> String {
    match err {
        ClientError::NotRunning => {
            "Motor luna-streamd não encontrado. Verifique a instalação.".to_string()
        }
        ClientError::Rpc(1001, _) => "Já existe uma gravação em andamento.".to_string(),
        ClientError::Rpc(1002, _) => "Nenhuma gravação em andamento.".to_string(),
        ClientError::Rpc(1003, _) => "O arquivo de saída já existe.".to_string(),
        ClientError::Rpc(1004, _) => {
            "Sem espaço suficiente ou permissão de escrita na pasta Vídeos/Luna.".to_string()
        }
        ClientError::Rpc(1005, _) => "Compartilhamento de tela cancelado.".to_string(),
        ClientError::Rpc(1006, _) => {
            "Nenhum codificador H.264 compatível foi encontrado no GStreamer.".to_string()
        }
        ClientError::Rpc(1007, _) => "Falha no pipeline de captura.".to_string(),
        ClientError::Rpc(1008, _) => "O replay já está ativo.".to_string(),
        ClientError::Rpc(1009, _) => "O replay não está ativo.".to_string(),
        ClientError::Rpc(1010, _) => "Aguarde alguns segundos para preencher o buffer.".to_string(),
        ClientError::Rpc(code, _) => {
            format!("O motor respondeu com um erro inesperado (código {code}).")
        }
        ClientError::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            "O motor não respondeu a tempo. Tente novamente.".to_string()
        }
        ClientError::Io(e) => format!("Erro de comunicação com o motor: {e}"),
        ClientError::Json(e) => format!("Resposta inválida do motor: {e}"),
    }
}

/// Localiza o binário `luna-streamd` no mesmo diretório do executável atual ou no PATH.
pub fn resolve_daemon_binary(current_exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(exe) = current_exe
        && let Some(parent) = exe.parent()
    {
        let candidate = parent.join("luna-streamd");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("luna-streamd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

pub struct SupervisorConfig {
    pub socket_path: PathBuf,
    pub config_path: PathBuf,
    pub clips_dir: PathBuf,
    pub daemon_bin_override: Option<PathBuf>,
    pub auto_spawn: bool,
}

pub struct SupervisorCallbacks {
    pub on_snapshot: Box<dyn FnMut(UiSnapshot) + Send>,
    pub on_show_window: Box<dyn FnMut() + Send>,
    pub on_quit: Box<dyn FnMut() + Send>,
    pub on_overlay: Box<dyn FnMut(OverlayEvent) + Send>,
}

struct HotkeyConfigureOutcome {
    generation: u64,
    result: Result<serde_json::Value, ClientError>,
}

/// `hotkeys.configure` pode esperar diálogo do portal; roda fora do loop do supervisor.
fn schedule_hotkeys_configure(
    tx: &mpsc::UnboundedSender<HotkeyConfigureOutcome>,
    socket_path: &Path,
    prefs: &UiPreferences,
    generation: u64,
) {
    let params = serde_json::to_value(prefs.to_hotkeys_configure_params()).unwrap_or_default();
    let socket_path = socket_path.to_path_buf();
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = call_poll(&socket_path, methods::HOTKEYS_CONFIGURE, params).await;
        let _ = tx.send(HotkeyConfigureOutcome { generation, result });
    });
}

/// Tick adaptativo: 1s só com janela visível e sessão ativa; 3s caso contrário.
fn poll_interval_for(window_visible: bool, recording: bool, replay_active: bool) -> Duration {
    if window_visible && (recording || replay_active) {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(3)
    }
}

fn format_buffer_label(buffered_ms: u64, duration_secs: u32) -> String {
    let clock = |ms: u64| {
        let secs = ms / 1000;
        format!("{}:{:02}", secs / 60, secs % 60)
    };
    format!(
        "{} / {}",
        clock(buffered_ms),
        clock(duration_secs as u64 * 1000)
    )
}

fn format_profile_summary(prefs: &UiPreferences) -> String {
    format!(
        "{} · {} fps · {} Kbps",
        prefs.resolution.label(),
        prefs.fps,
        prefs.bitrate_kbps
    )
}

pub async fn run_supervisor(
    cfg: SupervisorConfig,
    mut cmd_rx: mpsc::UnboundedReceiver<UiCommand>,
    tray: Option<TrayController>,
    mut callbacks: SupervisorCallbacks,
) {
    let mut prefs = UiPreferences::load_from(&cfg.config_path);

    let recordings_dir = cfg
        .clips_dir
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| cfg.clips_dir.clone());
    let cache_dir = paths::default_cache_dir().join("gallery");
    let mut gallery_mgr = GalleryManager::new(recordings_dir, cfg.clips_dir.clone(), cache_dir);
    gallery_mgr.refresh();

    let now = chrono::Local::now();
    let mut snapshot = UiSnapshot {
        daemon_connected: false,
        encoder_label: "Detectando encoder...".to_string(),
        replay_active: false,
        replay_buffer_label: String::new(),
        hotkeys: Vec::new(),
        can_save_clip: false,
        saving_clip: false,
        last_saved_label: String::new(),
        recording: false,
        record_paused: false,
        record_status_label: String::new(),
        error_banner: String::new(),
        hotkey_conflict_bind_id: String::new(),

        prefs: prefs.clone(),
        prefs_revision: 0,
        caps: SystemCapabilitiesResult::default(),
        audio_inputs: Vec::new(),
        audio_outputs: Vec::new(),
        gallery_items: gallery_mgr.visible_items(),
        recent_items: gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY),
        filter_date: String::new(),
        filter_end_date: String::new(),
        sort_field: GallerySortField::Recent,
        sort_order: SortOrder::Desc,
        confirming_delete_path: String::new(),
        profile_summary_label: format_profile_summary(&prefs),
        current_year: now.year(),
        current_month: now.month(),
        current_day: now.day(),
    };

    let mut window_visible = true;
    let mut spawned_child: Option<Child> = None;
    let mut last_spawn_attempt: Option<Instant> = None;
    let mut last_clip_at: Option<Instant> = None;
    let current_exe = env::current_exe().ok();

    // Emite o snapshot inicial
    (callbacks.on_snapshot)(snapshot.clone());

    let mut poll_period =
        poll_interval_for(window_visible, snapshot.recording, snapshot.replay_active);
    let mut poll_timer = tokio::time::interval(poll_period);
    poll_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let (hotkey_tx, mut hotkey_rx) = mpsc::unbounded_channel::<HotkeyConfigureOutcome>();
    let mut hotkey_generation: u64 = 0;
    let mut banner_tracker = ErrorBannerTracker::default();

    loop {
        let wanted_period =
            poll_interval_for(window_visible, snapshot.recording, snapshot.replay_active);
        if wanted_period != poll_period {
            poll_period = wanted_period;
            poll_timer = tokio::time::interval(poll_period);
            poll_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        }
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break; };
                match cmd {
                    UiCommand::ShowWindow => {
                        window_visible = true;
                        gallery_mgr.refresh();
                        snapshot.gallery_items = gallery_mgr.visible_items();
                        snapshot.recent_items = gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                        snapshot.confirming_delete_path.clear();
                        (callbacks.on_show_window)();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::WindowVisibilityChanged(v) => {
                        window_visible = v;
                        if window_visible {
                            gallery_mgr.refresh();
                            snapshot.gallery_items = gallery_mgr.visible_items();
                            snapshot.recent_items = gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                            snapshot.confirming_delete_path.clear();
                            (callbacks.on_snapshot)(snapshot.clone());
                        }
                    }
                    UiCommand::ToggleReplay => {
                        let mut overlay_event: Option<OverlayEvent> = None;
                        if snapshot.replay_active {
                            match call_poll(&cfg.socket_path, methods::REPLAY_STOP, serde_json::Value::Null).await {
                                Ok(_) => {
                                    snapshot.replay_active = false;
                                    snapshot.can_save_clip = false;
                                    clear_error_banner(&mut snapshot, &mut banner_tracker);
                                    snapshot.hotkey_conflict_bind_id.clear();
                                    overlay_event = Some(OverlayEvent {
                                        kind: OverlayKind::ReplayStopped,
                                        title: "Replay desativado".into(),
                                        subtitle: "Buffer encerrado".into(),
                                    });
                                }
                                Err(e) => {
                                    set_error_banner(
                                        &mut snapshot,
                                        &mut banner_tracker,
                                        format_rpc_error_pt_br(&e),
                                    );
                                }
                            }
                        } else {
                            let params = serde_json::to_value(prefs.to_replay_start_params()).unwrap_or_default();
                            match call_poll(&cfg.socket_path, methods::REPLAY_START, params).await {
                                Ok(_) => {
                                    snapshot.replay_active = true;
                                    clear_error_banner(&mut snapshot, &mut banner_tracker);
                                    snapshot.hotkey_conflict_bind_id.clear();
                                    overlay_event = Some(OverlayEvent {
                                        kind: OverlayKind::ReplayStarted,
                                        title: "Replay ativado".into(),
                                        subtitle: format!("Buffer de {}s ativo", prefs.replay_duration_secs),
                                    });
                                }
                                Err(e) => {
                                    snapshot.replay_active = false;
                                    set_error_banner(
                                        &mut snapshot,
                                        &mut banner_tracker,
                                        format_rpc_error_pt_br(&e),
                                    );
                                }
                            }
                        }
                        if let Some(event) = overlay_event {
                            (callbacks.on_overlay)(event);
                        }
                        sync_tray(&tray, &snapshot, &prefs).await;
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::SaveClip => {
                        // Cooldown de 1s entre clipes para evitar salvamentos em sequência rápida
                        let now = Instant::now();
                        if let Some(last) = last_clip_at
                            && now.duration_since(last) < Duration::from_secs(1)
                        {
                            // Cooldown: ignora só este comando, sem encerrar o loop do supervisor
                            continue;
                        }

                        let mut overlay_event: Option<OverlayEvent> = None;
                        if snapshot.replay_active && !snapshot.saving_clip {
                            snapshot.saving_clip = true;
                            (callbacks.on_snapshot)(snapshot.clone());

                            let params = serde_json::to_value(prefs.to_replay_save_params()).unwrap_or_default();
                            match call_poll(&cfg.socket_path, methods::REPLAY_SAVE, params).await {
                                Ok(res) => {
                                    if let Some(p) = res.get("path").and_then(|v| v.as_str()) {
                                        let file_name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("clipe");
                                        snapshot.last_saved_label = format!("Salvo: {file_name}");
                                        overlay_event = Some(OverlayEvent {
                                            kind: OverlayKind::ClipSaved,
                                            title: "Clipe salvo".into(),
                                            subtitle: file_name.into(),
                                        });
                                    }
                                    gallery_mgr.refresh();
                                    snapshot.gallery_items = gallery_mgr.visible_items();
                                    snapshot.recent_items = gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                                    clear_error_banner(&mut snapshot, &mut banner_tracker);
                                    snapshot.hotkey_conflict_bind_id.clear();
                                }
                                Err(e) => {
                                    set_error_banner(
                                        &mut snapshot,
                                        &mut banner_tracker,
                                        format_rpc_error_pt_br(&e),
                                    );
                                }
                            }
                            snapshot.saving_clip = false;
                            (callbacks.on_snapshot)(snapshot.clone());
                        }
                        let clip_saved = overlay_event.is_some();
                        if let Some(event) = overlay_event {
                            (callbacks.on_overlay)(event);
                        }
                        if clip_saved {
                            last_clip_at = Some(now);
                        }
                    }
                    UiCommand::OverlayEvent(event) => {
                        // Overlay recebido via socket IPC (atalho global, outro processo, etc.)
                        (callbacks.on_overlay)(event.clone());
                        // Se for clipe salvo, refresca galeria para o usuário ver o novo arquivo
                        if event.kind == OverlayKind::ClipSaved {
                            // Cooldown de 1s evita refresh duplicado quando o atalho é repetido
                            let now = Instant::now();
                            if let Some(last) = last_clip_at
                                && now.duration_since(last) < Duration::from_secs(1)
                            {
                                continue;
                            }
                            gallery_mgr.refresh();
                            let file_name = event.subtitle.clone();
                            snapshot.last_saved_label = format!("Salvo: {file_name}");
                            snapshot.gallery_items = gallery_mgr.visible_items();
                            snapshot.recent_items = gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                            clear_error_banner(&mut snapshot, &mut banner_tracker);
                            snapshot.hotkey_conflict_bind_id.clear();
                            (callbacks.on_snapshot)(snapshot.clone());
                            last_clip_at = Some(now);
                        }
                    }
                    UiCommand::ToggleRecord => {
                        let mut overlay_event: Option<OverlayEvent> = None;
                        if snapshot.recording {
                            match call_poll(&cfg.socket_path, methods::RECORD_STOP, serde_json::Value::Null).await {
                                Ok(res) => {
                                    snapshot.recording = false;
                                    clear_error_banner(&mut snapshot, &mut banner_tracker);
                                    snapshot.hotkey_conflict_bind_id.clear();
                                    if let Some(p) = res.get("path").and_then(|v| v.as_str()) {
                                        let file_name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("gravação");
                                        overlay_event = Some(OverlayEvent {
                                            kind: OverlayKind::RecordStopped,
                                            title: "Gravação salva".into(),
                                            subtitle: file_name.into(),
                                        });
                                    }
                                }
                                Err(e) => {
                                    set_error_banner(
                                        &mut snapshot,
                                        &mut banner_tracker,
                                        format_rpc_error_pt_br(&e),
                                    );
                                }
                            }
                        } else {
                            let params = serde_json::to_value(prefs.to_record_start_params()).unwrap_or_default();
                            match call_poll(&cfg.socket_path, methods::RECORD_START, params).await {
                                Ok(_) => {
                                    snapshot.recording = true;
                                    clear_error_banner(&mut snapshot, &mut banner_tracker);
                                    snapshot.hotkey_conflict_bind_id.clear();
                                    overlay_event = Some(OverlayEvent {
                                        kind: OverlayKind::RecordStarted,
                                        title: "Gravação iniciada".into(),
                                        subtitle: "Capturando vídeo e áudio".into(),
                                    });
                                }
                                Err(e) => {
                                    snapshot.recording = false;
                                    set_error_banner(
                                        &mut snapshot,
                                        &mut banner_tracker,
                                        format_rpc_error_pt_br(&e),
                                    );
                                }
                            }
                        }
                        if let Some(event) = overlay_event {
                            (callbacks.on_overlay)(event);
                        }
                        sync_tray(&tray, &snapshot, &prefs).await;
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::TogglePauseRecord => {
                        match call_poll(&cfg.socket_path, methods::RECORD_TOGGLE_PAUSE, serde_json::Value::Null).await {
                            Ok(_) => {
                                clear_error_banner(&mut snapshot, &mut banner_tracker);
                                snapshot.hotkey_conflict_bind_id.clear();
                            }
                            Err(e) => {
                                set_error_banner(
                                    &mut snapshot,
                                    &mut banner_tracker,
                                    format_rpc_error_pt_br(&e),
                                );
                            }
                        }
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::UpdatePreferences(mut new_prefs) => {
                        snapshot.prefs_revision = snapshot.prefs_revision.wrapping_add(1);
                        let requires_restart = prefs.requires_session_restart(&new_prefs);
                        if (snapshot.recording || snapshot.replay_active) && requires_restart {
                            set_error_banner(
                                &mut snapshot,
                                &mut banner_tracker,
                                "Pare a gravação ou o replay antes de alterar estas configurações."
                                    .to_string(),
                            );
                            (callbacks.on_snapshot)(snapshot.clone());
                            continue;
                        }
                        // Preserva os atalhos vigentes para não sobrescrever customizações feitas via CaptureHotkey
                        new_prefs.replay_hotkey = prefs.replay_hotkey.clone();
                        new_prefs.record_hotkey = prefs.record_hotkey.clone();
                        new_prefs.capture_hotkey = prefs.capture_hotkey.clone();
                        new_prefs.pause_hotkey = prefs.pause_hotkey.clone();
                        new_prefs.window_hotkey = prefs.window_hotkey.clone();
                        prefs = new_prefs;
                        // Salva preferências persistidas no disco (incluindo overlay_enabled)
                        let _ = prefs.save_to(&cfg.config_path);
                        snapshot.prefs = prefs.clone();
                        snapshot.profile_summary_label = format_profile_summary(&prefs);
                        hotkey_generation += 1;
                        schedule_hotkeys_configure(
                            &hotkey_tx,
                            &cfg.socket_path,
                            &prefs,
                            hotkey_generation,
                        );
                        sync_tray(&tray, &snapshot, &prefs).await;
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::CaptureHotkey { bind_id, trigger } => {
                        if !HOTKEY_IDS.contains(&bind_id.as_str()) {
                            continue;
                        }
                        let others = prefs.other_hotkeys(&bind_id);
                        match validate_hotkey(&trigger, &others) {
                            Ok(valid) => {
                                clear_error_banner(&mut snapshot, &mut banner_tracker);
                                snapshot.hotkey_conflict_bind_id.clear();
                                prefs.set_hotkey_for_id(&bind_id, valid);
                                let _ = prefs.save_to(&cfg.config_path);
                                snapshot.prefs = prefs.clone();
                                hotkey_generation += 1;
                                schedule_hotkeys_configure(
                                    &hotkey_tx,
                                    &cfg.socket_path,
                                    &prefs,
                                    hotkey_generation,
                                );
                                sync_tray(&tray, &snapshot, &prefs).await;
                            }
                            Err(err_msg) => {
                                snapshot.hotkey_conflict_bind_id = prefs
                                    .hotkey_conflict_owner(&bind_id, &trigger)
                                    .unwrap_or_default()
                                    .to_string();
                                set_error_banner(
                                    &mut snapshot,
                                    &mut banner_tracker,
                                    err_msg.to_string(),
                                );
                            }
                        }
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::ResetDefaultHotkeys => {
                        snapshot.hotkey_conflict_bind_id.clear();
                        prefs.reset_hotkeys_to_default();
                        let _ = prefs.save_to(&cfg.config_path);
                        snapshot.prefs = prefs.clone();
                        hotkey_generation += 1;
                        schedule_hotkeys_configure(
                            &hotkey_tx,
                            &cfg.socket_path,
                            &prefs,
                            hotkey_generation,
                        );
                        sync_tray(&tray, &snapshot, &prefs).await;
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::RefreshAudioDevices => {
                        match call_poll(&cfg.socket_path, methods::AUDIO_DEVICES, serde_json::Value::Null).await {
                            Ok(res) => {
                                if let Ok(devs) = serde_json::from_value::<AudioDevicesResult>(res) {
                                    snapshot.audio_inputs = devs.inputs;
                                    snapshot.audio_outputs = devs.outputs;
                                }
                            }
                            Err(_) => {
                                set_error_banner(
                                    &mut snapshot,
                                    &mut banner_tracker,
                                    "Motor desconectado — dispositivos de áudio indisponíveis."
                                        .to_string(),
                                );
                            }
                        }
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::RefreshGallery => {
                        gallery_mgr.refresh();
                        snapshot.gallery_items = gallery_mgr.visible_items();
                        snapshot.recent_items = gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                        snapshot.confirming_delete_path.clear();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::UpdateGalleryFilter(f) => {
                        gallery_mgr.set_filter(f.clone());
                        snapshot.filter_date = f.date.unwrap_or_default();
                        snapshot.filter_end_date = f.end_date.unwrap_or_default();
                        snapshot.gallery_items = gallery_mgr.visible_items();
                        snapshot.confirming_delete_path.clear();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::UpdateGallerySort { field, order } => {
                        gallery_mgr.set_sort(field, order);
                        snapshot.sort_field = field;
                        snapshot.sort_order = order;
                        snapshot.gallery_items = gallery_mgr.visible_items();
                        snapshot.confirming_delete_path.clear();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::RequestDeleteMedia(path) => {
                        gallery_mgr.request_delete(&path);
                        snapshot.confirming_delete_path = path.to_string_lossy().to_string();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::CancelDeleteMedia => {
                        gallery_mgr.cancel_delete();
                        snapshot.confirming_delete_path.clear();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::ConfirmDeleteMedia(path) => {
                        match gallery_mgr.confirm_delete(&path) {
                            Ok(true) => {
                                snapshot.gallery_items = gallery_mgr.visible_items();
                                snapshot.recent_items =
                                    gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                            }
                            // Falha ao apagar: sai da confirmação e explica o
                            // motivo, senão o item fica travado em "Excluir?".
                            Err(e) => {
                                set_error_banner(
                                    &mut snapshot,
                                    &mut banner_tracker,
                                    format!("Não foi possível excluir o arquivo: {e}"),
                                );
                            }
                            Ok(false) => {}
                        }
                        snapshot.confirming_delete_path.clear();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }

                    UiCommand::OpenMedia(path) => {
                        #[cfg(unix)]
                        {
                            if let Err(e) = Command::new("xdg-open").arg(path).spawn() {
                                tracing::warn!("falha ao abrir a mídia: {e}");
                                set_error_banner(
                                    &mut snapshot,
                                    &mut banner_tracker,
                                    "Não foi possível abrir a mídia.".to_string(),
                                );
                                (callbacks.on_snapshot)(snapshot.clone());
                            }
                        }
                    }
                    UiCommand::OpenCapturesDir | UiCommand::OpenClipsDir => {
                        let target = cfg.clips_dir.parent().unwrap_or(&cfg.clips_dir);
                        #[cfg(unix)]
                        {
                            if let Err(e) = Command::new("xdg-open").arg(target).spawn() {
                                tracing::warn!("falha ao abrir a pasta de capturas: {e}");
                                set_error_banner(
                                    &mut snapshot,
                                    &mut banner_tracker,
                                    "Não foi possível abrir a pasta de capturas.".to_string(),
                                );
                                (callbacks.on_snapshot)(snapshot.clone());
                            }
                        }
                    }
                    UiCommand::DismissError => {
                        clear_error_banner(&mut snapshot, &mut banner_tracker);
                        snapshot.hotkey_conflict_bind_id.clear();
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::UiError(message) => {
                        set_error_banner(&mut snapshot, &mut banner_tracker, message);
                        (callbacks.on_snapshot)(snapshot.clone());
                    }
                    UiCommand::Quit => {
                        if snapshot.recording {
                            let _ = call_poll(&cfg.socket_path, methods::RECORD_STOP, serde_json::Value::Null).await;
                        }
                        if snapshot.replay_active {
                            let _ = call_poll(&cfg.socket_path, methods::REPLAY_STOP, serde_json::Value::Null).await;
                        }
                        if let Some(mut child) = spawned_child.take() {
                            if let Some(pid) = child.id() {
                                #[cfg(unix)]
                                {
                                    // spawn usa process_group(0): -pid alcança o daemon e seus subprocessos
                                    let _ = kill(Pid::from_raw(-(pid as i32)), Signal::SIGTERM);
                                }
                            }
                            if tokio::time::timeout(Duration::from_secs(1), child.wait())
                                .await
                                .is_err()
                            {
                                let _ = child.kill().await;
                            }
                        }
                        (callbacks.on_quit)();
                        break;
                    }
                }
            }
            outcome = hotkey_rx.recv() => {
                let Some(outcome) = outcome else { continue; };
                // Resultado de chamada antiga já foi substituído por outra configuração.
                if outcome.generation == hotkey_generation {
                    match outcome.result {
                        Ok(res) => apply_hotkeys_result(&mut snapshot, res, &mut banner_tracker),
                        Err(e) => {
                            let message = format_rpc_error_pt_br(&e);
                            set_hotkey_error_banner(&mut snapshot, &mut banner_tracker, message);
                        }
                    }
                    sync_tray(&tray, &snapshot, &prefs).await;
                    (callbacks.on_snapshot)(snapshot.clone());
                }
            }
            _ = poll_timer.tick() => {
                // Atualiza data atual para o calendário
                let now = chrono::Local::now();
                snapshot.current_year = now.year();
                snapshot.current_month = now.month();
                snapshot.current_day = now.day();

                if let Some(child) = spawned_child.as_mut()
                    && let Ok(Some(_)) = child.try_wait()
                {
                    spawned_child = None;
                }

                // Conexão e inicialização com o daemon
                if !snapshot.daemon_connected {
                    match call_poll(&cfg.socket_path, methods::PING, serde_json::Value::Null).await {
                        Ok(_) => {
                            snapshot.daemon_connected = true;

                            if let Ok(res) = call_poll(&cfg.socket_path, methods::ENCODER_LIST, serde_json::Value::Null).await
                                && let Ok(info) = serde_json::from_value::<EncoderListResult>(res)
                                && let Some(selected) = info.selected
                            {
                                let kind = info.encoders.iter().find(|e| e.element == selected)
                                    .map(|e| match e.kind {
                                        luna_stream_proto::EncoderKind::Hardware => "GPU",
                                        luna_stream_proto::EncoderKind::Software => "Software",
                                    }).unwrap_or("GPU");
                                snapshot.encoder_label = format!("{selected} · {kind}");
                            }

                            if let Ok(res) = call_poll(&cfg.socket_path, methods::SYSTEM_CAPABILITIES, serde_json::Value::Null).await
                                && let Ok(c) = serde_json::from_value::<SystemCapabilitiesResult>(res)
                            {
                                prefs = prefs.sanitize_with_caps(&c);
                                snapshot.caps = c;
                                snapshot.prefs = prefs.clone();
                                snapshot.profile_summary_label = format_profile_summary(&prefs);
                            }

                            if let Ok(res) = call_poll(&cfg.socket_path, methods::AUDIO_DEVICES, serde_json::Value::Null).await
                                && let Ok(devs) = serde_json::from_value::<AudioDevicesResult>(res)
                            {
                                snapshot.audio_inputs = devs.inputs;
                                snapshot.audio_outputs = devs.outputs;
                            }

                            hotkey_generation += 1;
                            schedule_hotkeys_configure(
                                &hotkey_tx,
                                &cfg.socket_path,
                                &prefs,
                                hotkey_generation,
                            );
                        }
                        Err(ClientError::NotRunning) => {
                            // Backoff de 5s: binário quebrado não vira respawn a cada 1s para sempre
                            if cfg.auto_spawn
                                && spawned_child.is_none()
                                && last_spawn_attempt
                                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
                            {
                                let bin = cfg.daemon_bin_override.clone()
                                    .or_else(|| resolve_daemon_binary(current_exe.as_deref()));
                                if let Some(bin_path) = bin {
                                    let mut cmd = Command::new(&bin_path);
                                    cmd.stdin(Stdio::null())
                                        .stdout(Stdio::null())
                                        .stderr(Stdio::null());
                                    // Grupo de processo próprio para o SIGTERM do Quit alcançar tudo
                                    #[cfg(unix)]
                                    cmd.process_group(0);
                                    match cmd.spawn() {
                                        Ok(c) => {
                                            spawned_child = Some(c);
                                            last_spawn_attempt = Some(Instant::now());
                                        }
                                        Err(e) => {
                                            tracing::warn!("Falha ao auto-spawnar luna-streamd em {}: {e}", bin_path.display());
                                            let msg = "Motor indisponível: não foi possível iniciar luna-streamd.";
                                            let changed = snapshot.error_banner != msg;
                                            set_error_banner(
                                                &mut snapshot,
                                                &mut banner_tracker,
                                                msg.to_string(),
                                            );
                                            if changed {
                                                (callbacks.on_snapshot)(snapshot.clone());
                                            }
                                        }
                                    }
                                } else {
                                    let msg = "Motor indisponível: luna-streamd não encontrado. Verifique a instalação.";
                                    let changed = snapshot.error_banner != msg;
                                    set_error_banner(
                                        &mut snapshot,
                                        &mut banner_tracker,
                                        msg.to_string(),
                                    );
                                    if changed {
                                        (callbacks.on_snapshot)(snapshot.clone());
                                    }
                                }
                            }
                        }
                        Err(_) => {}
                    }
                }

                if snapshot.daemon_connected {
                    // Consulta replay.status
                    match call_poll(&cfg.socket_path, methods::REPLAY_STATUS, serde_json::Value::Null).await {
                        Ok(res) => {
                            if let Ok(st) = serde_json::from_value::<ReplayStatusResult>(res) {
                                snapshot.replay_active = st.active;
                                snapshot.can_save_clip = st.active && st.buffered_ms > 0 && !snapshot.saving_clip;
                                let total_secs = if st.duration_secs > 0 {
                                    st.duration_secs
                                } else {
                                    prefs.replay_duration_secs
                                };
                                snapshot.replay_buffer_label = format_buffer_label(st.buffered_ms, total_secs);
                                if let Some(err) = st.last_error {
                                    set_error_banner(&mut snapshot, &mut banner_tracker, err);
                                }
                            }
                        }
                        Err(ClientError::NotRunning) => {
                            // Mata o filho órfão antes de descartar, senão um segundo daemon subiria
                            if let Some(mut child) = spawned_child.take() {
                                let _ = child.start_kill();
                            }
                            snapshot.daemon_connected = false;
                            snapshot.replay_active = false;
                            snapshot.replay_buffer_label.clear();
                            snapshot.recording = false;
                            snapshot.can_save_clip = false;
                            set_error_banner(
                                &mut snapshot,
                                &mut banner_tracker,
                                "O motor reiniciou inesperadamente. Reative a captura se desejar."
                                    .to_string(),
                            );
                        }
                        Err(_) => {}
                    }

                    // Consulta record.status
                    match call_poll(&cfg.socket_path, methods::RECORD_STATUS, serde_json::Value::Null).await {
                        Ok(res) => {
                            if let Ok(st) = serde_json::from_value::<RecordStatusResult>(res) {
                                snapshot.recording = st.recording;
                                snapshot.record_paused = st.paused;
                                if st.recording {
                                    let total_secs = st.duration_ms / 1000;
                                    let h = total_secs / 3600;
                                    let m = (total_secs % 3600) / 60;
                                    let s = total_secs % 60;
                                    snapshot.record_status_label = format!("{h:02}:{m:02}:{s:02}");
                                } else {
                                    snapshot.record_status_label.clear();
                                }
                                if let Some(err) = st.last_error {
                                    set_error_banner(&mut snapshot, &mut banner_tracker, err);
                                }
                            }
                        }
                        Err(ClientError::NotRunning) => {
                            if let Some(mut child) = spawned_child.take() {
                                let _ = child.start_kill();
                            }
                            snapshot.daemon_connected = false;
                            snapshot.replay_active = false;
                            snapshot.recording = false;
                            snapshot.record_paused = false;
                        }
                        Err(_) => {}
                    }


                    // Fila de extração sequencial de thumbnails e duração (1 por tick)
                    if window_visible
                        && let Some((video_path, thumb_target)) = gallery_mgr.next_unprobed()
                    {
                        let params = serde_json::json!({
                            "path": video_path,
                            "thumb_output": thumb_target,
                        });
                        match call_poll(&cfg.socket_path, methods::MEDIA_INSPECT, params).await {
                            Ok(res) => {
                                if let Ok(insp) = serde_json::from_value::<MediaInspectResult>(res) {
                                    gallery_mgr.record_probe_result(&video_path, insp.duration_ms, insp.thumb_written);
                                } else {
                                    gallery_mgr.record_probe_result(&video_path, 0, false);
                                }
                            }
                            Err(_) => {
                                gallery_mgr.record_probe_result(&video_path, 0, false);
                            }
                        }
                        snapshot.gallery_items = gallery_mgr.visible_items();
                        snapshot.recent_items = gallery_mgr.recent_items(RECENT_ITEMS_CAPACITY);
                    }

                    sync_tray(&tray, &snapshot, &prefs).await;
                }

                if window_visible {
                    (callbacks.on_snapshot)(snapshot.clone());
                }
            }
        }
    }
}

async fn sync_tray(tray: &Option<TrayController>, snapshot: &UiSnapshot, prefs: &UiPreferences) {
    if let Some(t) = tray {
        t.update(TrayState {
            replay_active: snapshot.replay_active,
            can_save_clip: snapshot.can_save_clip,
            recording: snapshot.recording,
            replay_hotkey_label: format_hotkey_label(&prefs.replay_hotkey),
            record_hotkey_label: format_hotkey_label(&prefs.record_hotkey),
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ErrorBannerTracker, UiSnapshot, apply_hotkeys_result, poll_interval_for, set_error_banner,
        set_hotkey_error_banner,
    };
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn snapshot_deserializes_without_prefs_revision() {
        let mut legacy = serde_json::to_value(UiSnapshot::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("prefs_revision");

        let snapshot = serde_json::from_value::<UiSnapshot>(legacy).unwrap();

        assert_eq!(snapshot.prefs_revision, 0);
    }

    #[test]
    fn successful_hotkey_config_keeps_an_unrelated_error() {
        let mut snapshot = UiSnapshot::default();
        let mut banner_tracker = ErrorBannerTracker::default();
        set_hotkey_error_banner(
            &mut snapshot,
            &mut banner_tracker,
            "Falha ao registrar atalhos.".to_string(),
        );
        set_error_banner(
            &mut snapshot,
            &mut banner_tracker,
            "Falha ao iniciar a gravação.".to_string(),
        );

        apply_hotkeys_result(
            &mut snapshot,
            json!({"bindings": [{"id": "save_clip", "trigger": "ALT+F5", "bound": true}]}),
            &mut banner_tracker,
        );

        assert_eq!(snapshot.error_banner, "Falha ao iniciar a gravação.");
    }

    #[test]
    fn successful_hotkey_config_keeps_identical_unrelated_error() {
        let error = "Erro de comunicação com o motor.".to_string();
        let mut snapshot = UiSnapshot::default();
        let mut banner_tracker = ErrorBannerTracker::default();
        set_hotkey_error_banner(&mut snapshot, &mut banner_tracker, error.clone());
        set_error_banner(&mut snapshot, &mut banner_tracker, error.clone());

        apply_hotkeys_result(
            &mut snapshot,
            json!({"bindings": [{"id": "save_clip", "trigger": "ALT+F5", "bound": true}]}),
            &mut banner_tracker,
        );

        assert_eq!(snapshot.error_banner, error);
    }

    #[test]
    fn successful_hotkey_config_clears_its_previous_error() {
        let error = "Erro de comunicação com o motor.".to_string();
        let mut snapshot = UiSnapshot::default();
        let mut banner_tracker = ErrorBannerTracker::default();
        set_hotkey_error_banner(&mut snapshot, &mut banner_tracker, error);

        apply_hotkeys_result(
            &mut snapshot,
            json!({"bindings": [{"id": "save_clip", "trigger": "ALT+F5", "bound": true}]}),
            &mut banner_tracker,
        );

        assert!(snapshot.error_banner.is_empty());
        assert!(banner_tracker.hotkey_generation.is_none());
    }

    #[test]
    fn adaptive_poll_interval_matches_activity() {
        assert_eq!(poll_interval_for(true, true, false), Duration::from_secs(1));
        assert_eq!(poll_interval_for(true, false, true), Duration::from_secs(1));
        assert_eq!(
            poll_interval_for(true, false, false),
            Duration::from_secs(3)
        );
        assert_eq!(poll_interval_for(false, true, true), Duration::from_secs(3));
    }
}
