//! Gerenciamento unificado da sessão de captura, roteamento de pacotes e coexistência.

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::AppSink;
use luna_stream_proto::{
    AudioConfig, ContainerFormat, ErrorCode, HOTKEY_SAVE_CLIP, HotkeyBinding,
    HotkeysConfigureParams, HotkeysConfigureResult, RecordStartParams, RecordStartResult,
    RecordStatusResult, RecordStopResult, ReplaySaveParams, ReplaySaveResult, ReplayStartParams,
    ReplayStartResult, ReplayStatusResult, ReplayStopResult, RpcError, SourceKind, SystemAudioMode,
    VideoRecordConfig,
};
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as TokioMutex;
use tracing::error;

use crate::audio::router::{AudioGraph, AudioRouter};
use crate::encoder;
use crate::hotkey::{
    HotkeyAction, HotkeyHandle, dispatch_window_toggle, notify_clip_saved, notify_error,
    notify_recording_state,
};
use crate::muxer::{LiveRecordMuxer, write_clip_offline};
use crate::naming::{resolve_clip_path, resolve_output_path};
use crate::pipeline::{AudioSourceKind, VideoSource, describe_producer};
use crate::portal::{self, PortalSession};
use crate::replay_buffer::{EncodedPacket, ReplayRingBuffer, TrackId};
use crate::sync;
use crate::token_store::TokenStore;

pub struct CaptureSession {
    pipeline: gst::Pipeline,
    _portal_session: Option<PortalSession>,
    audio_router: Option<AudioRouter>,
    encoder_name: String,
    // Fixo pela criação: o codec de áudio do pipeline (mkv→Opus, mp4→AAC) não
    // muda em sessão compartilhada; consumidores de arquivo validam contra ele.
    format: ContainerFormat,
    tracks: Vec<TrackId>,
    replay_buffer: Arc<Mutex<Option<ReplayRingBuffer>>>,
    record_muxer: Arc<Mutex<Option<LiveRecordMuxer>>>,
    hotkey_bound: bool,
    hotkey_trigger: Option<String>,
    replay_duration_secs: u32,
    replay_max_ram_mb: u32,
    last_error: Arc<Mutex<Option<String>>>,
    bus_abort: tokio::task::AbortHandle,
}

impl CaptureSession {
    pub fn force_keyunit(&self) {
        let event = gstreamer_video::UpstreamForceKeyUnitEvent::builder()
            .all_headers(true)
            .build();
        if let Some(vsink) = self.pipeline.by_name("vsink") {
            let _ = vsink.send_event(event);
        }
    }
}

impl Drop for CaptureSession {
    fn drop(&mut self) {
        self.bus_abort.abort();
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[derive(Clone)]
pub struct SessionManager {
    session: Arc<TokioMutex<Option<CaptureSession>>>,
    // True enquanto start_new_session roda (diálogo do portal etc.); um segundo
    // start concorrente falha limpo em vez de abrir um segundo pipeline.
    starting: Arc<AtomicBool>,
    save_mutex: Arc<TokioMutex<()>>,
    record_defaults: Arc<TokioMutex<RecordStartParams>>,
    replay_defaults: Arc<TokioMutex<ReplayStartParams>>,
    clip_duration_secs: Arc<TokioMutex<u32>>,
    global_hotkey: Arc<TokioMutex<Option<HotkeyHandle>>>,
    hotkey_config: Arc<TokioMutex<HotkeysConfigureResult>>,
    hotkey_requested: Arc<TokioMutex<Vec<HotkeyBinding>>>,
    // Serializa o configure inteiro: evita deadlock por ordem de locks e
    // impede que um portal request antigo sobrescreva uma config mais nova
    configure_lock: Arc<TokioMutex<()>>,
}

/// Rebind só faz sentido se os triggers mudaram ou se o listener morreu;
/// re-registrar à toa reabre a janela de atalhos da DE.
pub fn needs_rebind(
    previous: &[HotkeyBinding],
    next: &[HotkeyBinding],
    listener_alive: bool,
) -> bool {
    !listener_alive || previous != next
}

impl SessionManager {
    pub fn new() -> Self {
        Self {
            session: Arc::new(TokioMutex::new(None)),
            starting: Arc::new(AtomicBool::new(false)),
            save_mutex: Arc::new(TokioMutex::new(())),
            record_defaults: Arc::new(TokioMutex::new(RecordStartParams::default())),
            replay_defaults: Arc::new(TokioMutex::new(ReplayStartParams::default())),
            clip_duration_secs: Arc::new(TokioMutex::new(30)),
            global_hotkey: Arc::new(TokioMutex::new(None)),
            hotkey_config: Arc::new(TokioMutex::new(HotkeysConfigureResult::default())),
            hotkey_requested: Arc::new(TokioMutex::new(Vec::new())),
            configure_lock: Arc::new(TokioMutex::new(())),
        }
    }

    pub async fn configure_hotkeys(
        &self,
        params: HotkeysConfigureParams,
        token_store: Arc<TokenStore>,
    ) -> HotkeysConfigureResult {
        let _configure_guard = self.configure_lock.lock().await;

        *self.record_defaults.lock().await = params.record_defaults;
        *self.replay_defaults.lock().await = params.replay_defaults;
        *self.clip_duration_secs.lock().await = params.clip_duration_secs;

        {
            let requested = self.hotkey_requested.lock().await;
            let handle = self.global_hotkey.lock().await;
            let listener_alive = handle.as_ref().is_some_and(|h| !h.is_finished());
            if !needs_rebind(&requested, &params.bindings, listener_alive) {
                return self.hotkey_config.lock().await.clone();
            }
        }

        let previous = self.hotkey_requested.lock().await.clone();
        let (action_tx, mut action_rx) = tokio::sync::mpsc::unbounded_channel();
        let (handle_opt, result) =
            crate::hotkey::bind_global_hotkeys(&params.bindings, action_tx, &previous).await;

        let mut hotkey_lock = self.global_hotkey.lock().await;
        match handle_opt {
            Some(handle) => {
                if let Some(old_handle) = hotkey_lock.replace(handle) {
                    old_handle.close();
                }
                *self.hotkey_config.lock().await = result.clone();
                *self.hotkey_requested.lock().await = params.bindings;

                let this = self.clone();
                tokio::spawn(async move {
                    while let Some(action) = action_rx.recv().await {
                        this.trigger_hotkey_action(action, &token_store).await;
                    }
                });
                result
            }
            None => {
                if hotkey_lock.is_some() {
                    // Falhou o rebind: mantém os atalhos antigos que funcionam
                    return self.hotkey_config.lock().await.clone();
                }
                *self.hotkey_config.lock().await = result.clone();
                result
            }
        }
    }

    pub async fn trigger_hotkey_action(&self, action: HotkeyAction, token_store: &TokenStore) {
        match action {
            HotkeyAction::SaveClip => {
                let clip_secs = *self.clip_duration_secs.lock().await;
                let (format, output_dir) = {
                    let defs = self.record_defaults.lock().await;
                    (defs.format, defs.output_dir.clone())
                };
                let params = ReplaySaveParams {
                    last_secs: Some(clip_secs),
                    format,
                    output_dir,
                    ..Default::default()
                };
                if let Err(e) = self.replay_save(params).await {
                    notify_error(
                        "Não foi possível salvar o clipe",
                        "Verifique se o replay buffer está ativo.",
                    )
                    .await;
                    error!("Falha ao salvar clipe via atalho: {e:?}");
                }
            }
            HotkeyAction::ToggleCapture => {
                let active = {
                    let lock = self.session.lock().await;
                    lock.as_ref()
                        .is_some_and(|s| sync::lock(&s.replay_buffer).is_some())
                };
                if active {
                    if let Err(e) = self.replay_stop().await {
                        notify_error("Falha ao parar captura", &e.to_string()).await;
                    }
                } else {
                    let params = self.replay_defaults.lock().await.clone();
                    if let Err(e) = self.replay_start(params, token_store).await {
                        notify_error("Falha ao iniciar captura", &e.to_string()).await;
                    }
                }
            }
            HotkeyAction::ToggleRecord => {
                let is_recording = self.record_status().await.recording;
                if is_recording {
                    match self.record_stop().await {
                        Ok(res) => notify_recording_state(false, &res.path).await,
                        Err(e) => notify_error("Falha ao parar gravação", &e.to_string()).await,
                    }
                } else {
                    let defaults = self.record_defaults.lock().await.clone();
                    match self.record_start(defaults, token_store).await {
                        Ok(res) => notify_recording_state(true, &res.path).await,
                        Err(e) => notify_error("Falha ao iniciar gravação", &e.to_string()).await,
                    }
                }
            }
            HotkeyAction::TogglePauseRecord => {
                if self.record_status().await.recording {
                    let _ = self.record_toggle_pause().await;
                }
            }
            HotkeyAction::ToggleWindow => {
                dispatch_window_toggle().await;
            }
        }
    }

    /// Cria a sessão de captura do zero: sonda encoder, abre a fonte de vídeo,
    /// monta o pipeline produtor, conecta os appsink ao replay buffer e/ou muxer
    /// de gravação e starts o monitoring do bus. Compartilhado por record_start e replay_start.
    ///
    /// `replay` = Some((duration_secs, max_ram_mb)) inicia o buffer de replay;
    /// `record_output` = Some(path) inicia a gravação contínua após o pipeline ir a Playing.
    #[allow(clippy::too_many_arguments)]
    async fn start_new_session(
        &self,
        token_store: &TokenStore,
        source: SourceKind,
        fps: u32,
        video: &VideoRecordConfig,
        audio: &AudioConfig,
        format: ContainerFormat,
        replay: Option<(u32, u32)>,
        record_output: Option<PathBuf>,
        bind_hotkey: bool,
    ) -> Result<CaptureSession, RpcError> {
        let probed = encoder::probe();
        let enc = if let Ok(override_enc) = std::env::var("LUNA_STREAM_ENCODER") {
            probed
                .into_iter()
                .find(|e| e.element == override_enc)
                .ok_or(ErrorCode::NoEncoder)?
        } else {
            probed.into_iter().next().ok_or(ErrorCode::NoEncoder)?
        };

        let (video_src, portal_session, audio_src) = match source {
            SourceKind::Test => (VideoSource::Test, None, AudioSourceKind::Test),
            SourceKind::Screen => {
                #[cfg(unix)]
                let result: Result<
                    (VideoSource, Option<PortalSession>, AudioSourceKind),
                    RpcError,
                > = {
                    let portal = portal::open_screen(token_store).await?;
                    let raw_fd = portal.fd.as_raw_fd();
                    let node_id = portal.node_id;
                    Ok((
                        VideoSource::PipeWire {
                            fd: raw_fd,
                            node_id,
                        },
                        Some(portal),
                        AudioSourceKind::PipeWire,
                    ))
                };
                #[cfg(windows)]
                let result = Err(RpcError::new(
                    ErrorCode::Internal as i32,
                    "Captura de tela não implementada no Windows (marco W2)".to_string(),
                ));
                result?
            }
        };

        let audio_router =
            if audio_src == AudioSourceKind::PipeWire && audio.mode == SystemAudioMode::Isolated {
                let game = if audio.game {
                    Some("luna_game".to_string())
                } else {
                    None
                };
                let voice = if audio.voice {
                    Some("luna_voice".to_string())
                } else {
                    None
                };
                if game.is_some() || voice.is_some() {
                    let mut router = AudioRouter::new(game, voice);
                    let _ = router.sync().await;
                    router.start_periodic_sync(Duration::from_secs(2));
                    Some(router)
                } else {
                    None
                }
            } else {
                None
            };

        let (desc, tracks) =
            describe_producer(&video_src, &enc, fps, video, audio, audio_src, format);

        let elem = gst::parse::launch(&desc).map_err(|e| {
            error!("Erro compilando pipeline produtor: {e}");
            RpcError::with_data(
                ErrorCode::PipelineFailed as i32,
                ErrorCode::PipelineFailed.message(),
                serde_json::json!({ "error": e.to_string(), "pipeline": desc }),
            )
        })?;

        let pipeline = elem
            .dynamic_cast::<gst::Pipeline>()
            .map_err(|_| RpcError::from(ErrorCode::PipelineFailed))?;

        let replay_buffer: Arc<Mutex<Option<ReplayRingBuffer>>> =
            Arc::new(Mutex::new(replay.map(|(duration_secs, max_ram_mb)| {
                ReplayRingBuffer::new(
                    Duration::from_secs(duration_secs as u64),
                    (max_ram_mb as u64) * 1024 * 1024,
                )
            })));
        let record_muxer: Arc<Mutex<Option<LiveRecordMuxer>>> = Arc::new(Mutex::new(None));
        let last_error = Arc::new(Mutex::new(None));

        for track in &tracks {
            let sink_elem = pipeline
                .by_name(track.sink_name())
                .ok_or(ErrorCode::PipelineFailed)?;
            let appsink = sink_elem
                .dynamic_cast::<AppSink>()
                .map_err(|_| RpcError::from(ErrorCode::PipelineFailed))?;

            let rb_clone = Arc::clone(&replay_buffer);
            let rm_clone = Arc::clone(&record_muxer);
            let trk = *track;

            appsink.set_callbacks(
                gstreamer_app::AppSinkCallbacks::builder()
                    .new_sample(move |sink| {
                        if let Ok(sample) = sink.pull_sample()
                            && let (Some(buffer), Some(caps)) = (sample.buffer(), sample.caps())
                        {
                            let pkt = EncodedPacket {
                                track: trk,
                                buffer: buffer.to_owned(),
                                caps: caps.to_owned(),
                            };
                            if let Some(ref mut rb) = *sync::lock(&rb_clone) {
                                rb.push(pkt.clone());
                            }
                            if let Some(ref rm) = *sync::lock(&rm_clone) {
                                rm.push(&pkt);
                            }
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }

        pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| RpcError::new(ErrorCode::PipelineFailed as i32, format!("{e:?}")))?;

        if let Some(output_path) = record_output {
            let muxer = LiveRecordMuxer::start(&tracks, format, output_path, enc.element.clone())?;
            *sync::lock(&record_muxer) = Some(muxer);
        }

        let bus_err_clone = Arc::clone(&last_error);
        let bus_rm_clone = Arc::clone(&record_muxer);
        let bus_rb_clone = Arc::clone(&replay_buffer);
        let bus = pipeline.bus().ok_or(ErrorCode::PipelineFailed)?;

        let bus_task = tokio::spawn(async move {
            let bus = bus;
            tokio::task::spawn_blocking(move || {
                while let Some(msg) = bus.timed_pop_filtered(
                    gst::ClockTime::from_mseconds(500),
                    &[gst::MessageType::Error, gst::MessageType::Eos],
                ) {
                    if let gst::MessageView::Error(err) = msg.view() {
                        let err_msg = err.error().to_string();
                        error!("Erro fatal no barramento do pipeline produtor: {err_msg}");
                        *sync::lock(&bus_err_clone) = Some(err_msg.clone());
                        let rm = sync::lock(&bus_rm_clone).take();
                        if let Some(muxer) = rm {
                            tokio::spawn(async move {
                                let _ = muxer.stop().await;
                            });
                        }
                        *sync::lock(&bus_rb_clone) = None;
                        tokio::spawn(async move {
                            notify_error("Erro de captura", &err_msg).await;
                        });
                        break;
                    }
                }
            })
            .await
        });

        // Configuração de hotkey via gerenciador global de atalhos
        let (hotkey_bound, hotkey_trigger) = if bind_hotkey {
            let cfg = self.hotkey_config.lock().await;
            let clip = cfg.get(HOTKEY_SAVE_CLIP);
            (
                clip.map(|c| c.bound).unwrap_or(false),
                clip.map(|c| c.trigger.clone()),
            )
        } else {
            (false, None)
        };

        Ok(CaptureSession {
            pipeline,
            _portal_session: portal_session,
            audio_router,
            encoder_name: enc.element.clone(),
            format,
            tracks,
            replay_buffer,
            record_muxer,
            hotkey_bound,
            hotkey_trigger: hotkey_trigger.clone(),
            replay_duration_secs: replay.map(|(d, _)| d).unwrap_or(30),
            replay_max_ram_mb: replay.map(|(_, r)| r).unwrap_or(512),
            last_error,
            bus_abort: bus_task.abort_handle(),
        })
    }

    pub async fn record_start(
        &self,
        params: RecordStartParams,
        token_store: &TokenStore,
    ) -> Result<RecordStartResult, RpcError> {
        #[cfg(unix)]
        let dump_graph = {
            if params.output.is_none() && params.game_name.is_none() {
                tokio::process::Command::new("pw-dump")
                    .output()
                    .await
                    .ok()
                    .and_then(|o| String::from_utf8(o.stdout).ok())
                    .and_then(|s| AudioGraph::from_json(&s).ok())
            } else {
                None
            }
        };
        #[cfg(windows)]
        let dump_graph = None;

        let output_path = resolve_output_path(
            params.output.as_deref(),
            params.output_dir.as_deref(),
            params.game_name.as_deref(),
            params.format,
            dump_graph.as_ref(),
            std::process::id(),
        )?;

        // Caminho rápido + reserva atômica: o start lento (diálogo do portal)
        // roda fora do lock, então status/stop respondem enquanto o diálogo abre.
        let _starting_guard = {
            let mut lock = self.session.lock().await;

            if let Some(ref mut session) = *lock {
                if sync::lock(&session.record_muxer).is_some() {
                    return Err(ErrorCode::AlreadyRecording.into());
                }
                ensure_format_matches(session, params.format)?;
                ensure_audio_tracks_available(session, &params.audio)?;

                let muxer = LiveRecordMuxer::start(
                    &session.tracks,
                    params.format,
                    output_path.clone(),
                    session.encoder_name.clone(),
                )?;
                *sync::lock(&session.record_muxer) = Some(muxer);
                session.force_keyunit();

                return Ok(RecordStartResult {
                    encoder: session.encoder_name.clone(),
                    path: output_path,
                    format: params.format,
                    shared_session: true,
                });
            }

            if self.starting.swap(true, Ordering::SeqCst) {
                return Err(starting_error());
            }
            StartingGuard(self.starting.clone())
        };

        // Sessão não existe: cria nova sessão de captura com encode único
        let session = self
            .start_new_session(
                token_store,
                params.source,
                params.fps,
                &params.video,
                &params.audio,
                params.format,
                None,
                Some(output_path.clone()),
                false,
            )
            .await?;
        let encoder = session.encoder_name.clone();

        let mut lock = self.session.lock().await;
        if lock.is_some() {
            // Com o guard de starting não deveria acontecer; se acontecer,
            // descarta a duplicata (Drop da CaptureSession limpa o pipeline).
            return Err(starting_error());
        }
        *lock = Some(session);

        Ok(RecordStartResult {
            encoder,
            path: output_path,
            format: params.format,
            shared_session: false,
        })
    }

    pub async fn record_status(&self) -> RecordStatusResult {
        let lock = self.session.lock().await;
        if let Some(ref session) = *lock
            && let Some(ref muxer) = *sync::lock(&session.record_muxer)
        {
            let (duration_ms, bytes_written, path, encoder, format, last_err, paused) =
                muxer.status();
            return RecordStatusResult {
                recording: true,
                paused,
                path: Some(path),
                duration_ms,
                bytes_written,
                encoder: Some(encoder),
                format: Some(format),
                last_error: last_err.or_else(|| sync::lock(&session.last_error).take()),
            };
        }

        RecordStatusResult {
            recording: false,
            paused: false,
            path: None,
            duration_ms: 0,
            bytes_written: 0,
            encoder: None,
            format: None,
            last_error: None,
        }
    }

    pub async fn record_toggle_pause(&self) -> Result<bool, RpcError> {
        let lock = self.session.lock().await;
        if let Some(ref session) = *lock
            && let Some(ref muxer) = *sync::lock(&session.record_muxer)
        {
            return Ok(muxer.toggle_pause());
        }
        Err(ErrorCode::NotRecording.into())
    }

    pub async fn record_stop(&self) -> Result<RecordStopResult, RpcError> {
        // Tira o muxer rápido; o stop (join do worker + EOS, até ~5s) roda fora
        // do lock para não bloquear status.
        let muxer = {
            let mut lock = self.session.lock().await;
            let session = lock.as_mut().ok_or(ErrorCode::NotRecording)?;
            session
                .record_muxer
                .lock()
                .unwrap()
                .take()
                .ok_or(ErrorCode::NotRecording)?
        };
        let res = muxer.stop().await;

        // Se replay não estiver ativo, encerra a sessão de captura — inclusive quando o
        // stop falhou, para não deixar a sessão morta ocupando o manager. O re-check
        // do muxer protege contra um record_start que tenha adicionado muxer novo
        // enquanto o stop estava rodando.
        let taken = {
            let mut lock = self.session.lock().await;
            let idle = lock.as_ref().is_some_and(|s| {
                sync::lock(&s.record_muxer).is_none() && sync::lock(&s.replay_buffer).is_none()
            });
            if idle { lock.take() } else { None }
        };
        if let Some(s) = taken {
            teardown_session(s).await;
        }

        res
    }

    pub async fn replay_start(
        &self,
        params: ReplayStartParams,
        token_store: &TokenStore,
    ) -> Result<ReplayStartResult, RpcError> {
        params.validate()?;

        // Caminho rápido + reserva atômica; o start lento roda fora do lock.
        let _starting_guard = {
            let mut lock = self.session.lock().await;

            if let Some(ref mut session) = *lock {
                if sync::lock(&session.replay_buffer).is_some() {
                    return Err(ErrorCode::AlreadyReplaying.into());
                }
                ensure_audio_tracks_available(session, &params.audio)?;

                let rb = ReplayRingBuffer::new(
                    Duration::from_secs(params.duration_secs as u64),
                    (params.max_ram_mb as u64) * 1024 * 1024,
                );
                *sync::lock(&session.replay_buffer) = Some(rb);
                session.replay_duration_secs = params.duration_secs;
                session.replay_max_ram_mb = params.max_ram_mb;

                return Ok(ReplayStartResult {
                    encoder: session.encoder_name.clone(),
                    duration_secs: params.duration_secs,
                    max_ram_mb: params.max_ram_mb,
                    shared_session: true,
                    hotkey_bound: session.hotkey_bound,
                    hotkey_trigger: session.hotkey_trigger.clone(),
                });
            }

            if self.starting.swap(true, Ordering::SeqCst) {
                return Err(starting_error());
            }
            StartingGuard(self.starting.clone())
        };

        // Sessão não existe: cria nova sessão de captura para o Replay
        let session = self
            .start_new_session(
                token_store,
                params.source,
                params.fps,
                &params.video,
                &params.audio,
                params.format,
                Some((params.duration_secs, params.max_ram_mb)),
                None,
                params.hotkey,
            )
            .await?;
        let result = ReplayStartResult {
            encoder: session.encoder_name.clone(),
            duration_secs: params.duration_secs,
            max_ram_mb: params.max_ram_mb,
            shared_session: false,
            hotkey_bound: session.hotkey_bound,
            hotkey_trigger: session.hotkey_trigger.clone(),
        };

        let mut lock = self.session.lock().await;
        if lock.is_some() {
            // Com o guard de starting não deveria acontecer; descarta a duplicata.
            return Err(starting_error());
        }
        *lock = Some(session);

        Ok(result)
    }

    pub async fn replay_save(
        &self,
        params: ReplaySaveParams,
    ) -> Result<ReplaySaveResult, RpcError> {
        params.validate()?;
        let _guard = self.save_mutex.lock().await;

        let snapshot = {
            let lock = self.session.lock().await;
            let session = lock.as_ref().ok_or(ErrorCode::NotReplaying)?;
            let mut rb_lock = sync::lock(&session.replay_buffer);
            let rb = rb_lock.as_mut().ok_or(ErrorCode::NotReplaying)?;
            ensure_format_matches(session, params.format)?;

            let window = params.last_secs.map(|s| Duration::from_secs(s as u64));
            rb.snapshot(window).map_err(RpcError::from)?
        };

        let dump_graph = if params.game_name.is_none() {
            tokio::time::timeout(
                Duration::from_millis(200),
                tokio::process::Command::new("pw-dump").output(),
            )
            .await
            .ok()
            .and_then(|res| res.ok())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| AudioGraph::from_json(&s).ok())
        } else {
            None
        };

        let clip_path = resolve_clip_path(
            params.output_dir.as_deref(),
            params.game_name.as_deref(),
            params.format,
            dump_graph.as_ref(),
            std::process::id(),
            snapshot.total_bytes,
        )?;

        let end_gop_seq = snapshot.end_gop_seq;
        let snap_duration_ms = snapshot
            .end_pts
            .saturating_sub(snapshot.start_pts)
            .mseconds();

        let t0 = Instant::now();
        let path_clone = clip_path.clone();
        let format = params.format;

        let bytes_written =
            tokio::task::spawn_blocking(move || write_clip_offline(snapshot, format, &path_clone))
                .await
                .map_err(|_| RpcError::from(ErrorCode::Internal))??;

        let elapsed_ms = t0.elapsed().as_millis() as u64;

        if params.clear_after_save {
            let lock = self.session.lock().await;
            if let Some(ref session) = *lock
                && let Some(ref mut rb) = *sync::lock(&session.replay_buffer)
            {
                rb.clear_through(end_gop_seq);
            }
        }

        let notif_path = clip_path.clone();
        tokio::spawn(async move {
            notify_clip_saved(&notif_path).await;
        });

        Ok(ReplaySaveResult {
            path: clip_path,
            duration_ms: snap_duration_ms,
            bytes_written,
            elapsed_ms,
        })
    }

    pub async fn replay_status(&self) -> ReplayStatusResult {
        let lock = self.session.lock().await;
        let cfg = self.hotkey_config.lock().await;
        if let Some(ref session) = *lock
            && let Some(ref rb) = *sync::lock(&session.replay_buffer)
        {
            let (buffered_ms, ram_bytes) = rb.status();
            return ReplayStatusResult {
                active: true,
                buffered_ms,
                ram_bytes,
                duration_secs: session.replay_duration_secs,
                max_ram_mb: session.replay_max_ram_mb,
                encoder: Some(session.encoder_name.clone()),
                hotkey_bound: cfg.get(HOTKEY_SAVE_CLIP).map(|c| c.bound).unwrap_or(false),
                last_error: sync::lock(&session.last_error).take(),
            };
        }

        ReplayStatusResult {
            active: false,
            buffered_ms: 0,
            ram_bytes: 0,
            duration_secs: 0,
            max_ram_mb: 0,
            encoder: None,
            hotkey_bound: cfg.get(HOTKEY_SAVE_CLIP).map(|c| c.bound).unwrap_or(false),
            last_error: None,
        }
    }

    pub async fn replay_stop(&self) -> Result<ReplayStopResult, RpcError> {
        let (buffered_ms, taken) = {
            let mut lock = self.session.lock().await;
            let session = lock.as_mut().ok_or(ErrorCode::NotReplaying)?;

            let rb = sync::lock(&session.replay_buffer)
                .take()
                .ok_or(ErrorCode::NotReplaying)?;
            let (buffered_ms, _) = rb.status();
            drop(rb);

            let rec_active = sync::lock(&session.record_muxer).is_some();
            let taken = if !rec_active { lock.take() } else { None };
            (buffered_ms, taken)
        };
        if let Some(s) = taken {
            teardown_session(s).await;
        }

        Ok(ReplayStopResult {
            discarded_ms: buffered_ms,
        })
    }

    pub async fn shutdown(&self) -> Option<RecordStopResult> {
        if let Some(h) = self.global_hotkey.lock().await.take() {
            h.close();
        }
        let mut lock = self.session.lock().await;
        if let Some(s) = lock.take() {
            let mut stop_res = None;
            let maybe_muxer = sync::lock(&s.record_muxer).take();
            if let Some(muxer) = maybe_muxer {
                stop_res = muxer.stop().await.ok();
            }
            teardown_session(s).await;
            return stop_res;
        }
        None
    }
}

/// Trilhas de áudio que um AudioConfig exige no pipeline (mesma regra do describe_producer).
fn required_audio_tracks(audio: &AudioConfig) -> Vec<TrackId> {
    let mut tracks = Vec::new();
    if audio.game || audio.voice || audio.microphone {
        tracks.push(TrackId::AudioMix);
        if audio.separate_tracks {
            if audio.game {
                tracks.push(TrackId::AudioGame);
            }
            if audio.voice {
                tracks.push(TrackId::AudioVoice);
            }
            if audio.microphone {
                tracks.push(TrackId::AudioMic);
            }
        }
    }
    tracks
}

/// Em sessão compartilhada o codec de áudio é fixo pela criação; um formato
/// diferente faria o muxer escolher o parser errado para os packets.
fn ensure_format_matches(
    session: &CaptureSession,
    format: ContainerFormat,
) -> Result<(), RpcError> {
    if session.format != format {
        return Err(RpcError::new(
            ErrorCode::InvalidParams as i32,
            format!(
                "A sessão atual usa {:?}; pare a captura para usar outro formato.",
                session.format
            ),
        ));
    }
    Ok(())
}

/// Numa sessão existente as trilhas são fixas; se a config nova pede trilha que
/// não existe, falha em vez de entregar clipe/gravação sem áudio.
fn ensure_audio_tracks_available(
    session: &CaptureSession,
    audio: &AudioConfig,
) -> Result<(), RpcError> {
    let missing = required_audio_tracks(audio)
        .into_iter()
        .any(|t| !session.tracks.contains(&t));
    if missing {
        return Err(RpcError::new(
            ErrorCode::InvalidParams as i32,
            "A sessão atual não tem as trilhas de áudio pedidas; pare a captura e reinicie."
                .to_string(),
        ));
    }
    Ok(())
}

/// RAII: solta o guard de "starting" mesmo em panic ou caminhos de erro.
struct StartingGuard(Arc<AtomicBool>);

impl Drop for StartingGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn starting_error() -> RpcError {
    RpcError::new(
        ErrorCode::InvalidParams as i32,
        "Uma captura já está sendo iniciada; aguarde.".to_string(),
    )
}

/// Encerra a sessão de captura: aborta o bus, para o router de áudio e manda o
/// pipeline para Null (sempre fora de callbacks do bus).
async fn teardown_session(mut s: CaptureSession) {
    s.bus_abort.abort();
    if let Some(mut router) = s.audio_router.take() {
        router.stop().await;
    }
    let _ = tokio::task::spawn_blocking(move || {
        let _ = s.pipeline.set_state(gst::State::Null);
    })
    .await;
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}
