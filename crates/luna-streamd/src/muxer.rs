//! Muxers assíncronos e desacoplados: escrita rápida de clipes e gravação contínua.

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::AppSrc;
use luna_stream_proto::{ContainerFormat, ErrorCode, RecordStopResult, RpcError};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

use crate::replay_buffer::{ClipSnapshot, EncodedPacket, TrackId};
use crate::sync;

/// Valida o caminho de saída antes de escrever.
pub fn validate_output(path: &Path) -> Result<(), RpcError> {
    // Aspa no path quebraria a string do pipeline GStreamer (location="{path}"): rejeita aqui,
    // que é o único ponto de entrada de paths de saída vindos do cliente.
    if path.to_str().is_some_and(|s| s.contains('"')) {
        return Err(ErrorCode::InvalidParams.into());
    }

    if path.exists() {
        return Err(ErrorCode::OutputExists.into());
    }

    let parent = path.parent().ok_or(ErrorCode::OutputNotWritable)?;
    if !parent.exists() {
        return Err(ErrorCode::OutputNotWritable.into());
    }

    // Testa permissão de escrita criando e removendo arquivo temporário
    let test_file = parent.join(format!(".luna_write_test_{}", std::process::id()));
    match fs::write(&test_file, b"") {
        Ok(_) => {
            let _ = fs::remove_file(test_file);
            Ok(())
        }
        Err(_) => Err(ErrorCode::OutputNotWritable.into()),
    }
}

fn rebase_buffer(packet: &EncodedPacket, base_pts: gst::ClockTime) -> Option<gst::Buffer> {
    let pts = packet.pts()?;
    if pts < base_pts {
        return None;
    }
    let rebased_pts = pts.saturating_sub(base_pts);
    let mut buf = packet.buffer.copy();
    let b = buf.get_mut()?;
    b.set_pts(rebased_pts);
    if let Some(dts) = packet.dts() {
        b.set_dts(dts.saturating_sub(base_pts));
    }
    Some(buf)
}

/// Escreve um clipe para disco de forma não-live na velocidade do SSD (< 1 s).
pub fn write_clip_offline(
    snapshot: ClipSnapshot,
    format: ContainerFormat,
    output: &Path,
) -> Result<u64, RpcError> {
    validate_output(output)?;

    if snapshot.segments.is_empty() {
        return Err(ErrorCode::ReplayEmpty.into());
    }

    let mut raw_packets_by_track: BTreeMap<TrackId, Vec<&EncodedPacket>> = BTreeMap::new();
    let mut caps_by_track: HashMap<TrackId, gst::Caps> = HashMap::new();

    for seg in &snapshot.segments {
        for pkt in &seg.packets {
            caps_by_track
                .entry(pkt.track)
                .or_insert_with(|| pkt.caps.clone());
            raw_packets_by_track.entry(pkt.track).or_default().push(pkt);
        }
    }

    // Deve conter obrigatoriamente a trilha de vídeo com pelo menos um pacote
    let video_packets = match raw_packets_by_track.get(&TrackId::Video) {
        Some(pkts) if !pkts.is_empty() => pkts,
        _ => return Err(ErrorCode::ReplayEmpty.into()),
    };

    // Rebase individual por trilha: alinha cada fluxo em 0s respeitando diferenças de clock/encoder
    let mut packets_by_track: BTreeMap<TrackId, Vec<gst::Buffer>> = BTreeMap::new();
    for (track, pkts) in &raw_packets_by_track {
        if let Some(first_pkt) = pkts.first() {
            let base_pts = first_pkt.pts().unwrap_or(gst::ClockTime::ZERO);
            let mut bufs = Vec::with_capacity(pkts.len());
            for pkt in pkts {
                if let Some(buf) = rebase_buffer(pkt, base_pts) {
                    bufs.push(buf);
                }
            }
            if !bufs.is_empty() {
                packets_by_track.insert(*track, bufs);
            }
        }
    }

    let out_str = output.to_string_lossy();
    let mux_and_sink = match format {
        ContainerFormat::Mp4 => {
            format!(
                "mp4mux fragment-duration=1000 name=mux ! filesink buffer-mode=unbuffered location=\"{out_str}\""
            )
        }
        ContainerFormat::Mkv => {
            format!(
                "matroskamux min-cluster-duration=500000000 offset-to-zero=true name=mux ! filesink buffer-mode=unbuffered location=\"{out_str}\""
            )
        }
    };

    // Monta appsrc apenas para as trilhas que possuem buffers presentes
    let mut parts = Vec::new();
    let mut active_tracks = Vec::new();

    for (idx, (track, _)) in packets_by_track.iter().enumerate() {
        let parser = match track {
            TrackId::Video => "h264parse",
            _ => {
                if let Some(caps) = caps_by_track.get(track) {
                    let name = caps.structure(0).map(|s| s.name().as_str()).unwrap_or("");
                    if name.contains("opus") {
                        "opusparse"
                    } else {
                        "aacparse"
                    }
                } else {
                    "aacparse"
                }
            }
        };

        parts.push(format!(
            "appsrc name=src_{idx} format=time is-live=false ! {parser} ! queue max-size-buffers=0 max-size-time=0 max-size-bytes=0 ! mux."
        ));
        active_tracks.push(*track);
    }
    parts.push(mux_and_sink);

    let desc = parts.join(" ");
    let elem = gst::parse::launch(&desc).map_err(|e| {
        error!("Erro compilando pipeline de clipe offline: {e}");
        RpcError::with_data(
            ErrorCode::PipelineFailed as i32,
            ErrorCode::PipelineFailed.message(),
            serde_json::json!({ "error": e.to_string() }),
        )
    })?;

    let pipeline = elem
        .dynamic_cast::<gst::Pipeline>()
        .map_err(|_| RpcError::from(ErrorCode::PipelineFailed))?;

    // Configura caps nos appsrc antes de iniciar reprodução
    for (idx, track) in active_tracks.iter().enumerate() {
        let src_elem = pipeline
            .by_name(&format!("src_{idx}"))
            .ok_or(ErrorCode::PipelineFailed)?;
        let appsrc = src_elem
            .dynamic_cast::<AppSrc>()
            .map_err(|_| RpcError::from(ErrorCode::PipelineFailed))?;
        if let Some(caps) = caps_by_track.get(track) {
            appsrc.set_caps(Some(caps));
        }
    }

    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| RpcError::new(ErrorCode::PipelineFailed as i32, format!("{e:?}")))?;

    // Empurra os buffers e emite EOS
    for (idx, track) in active_tracks.iter().enumerate() {
        let src_elem = pipeline
            .by_name(&format!("src_{idx}"))
            .ok_or(ErrorCode::PipelineFailed)?;
        let appsrc = src_elem
            .dynamic_cast::<AppSrc>()
            .map_err(|_| RpcError::from(ErrorCode::PipelineFailed))?;

        if let Some(bufs) = packets_by_track.get(track) {
            for buf in bufs {
                let _ = appsrc.push_buffer(buf.clone());
            }
        }
        let _ = appsrc.end_of_stream();
    }

    // Aguarda o término da muxagem; erro no bus ou timeout = clipe inválido
    if let Some(bus) = pipeline.bus() {
        match bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(5),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        ) {
            Some(msg) => {
                if let gst::MessageView::Error(err) = msg.view() {
                    let _ = pipeline.set_state(gst::State::Null);
                    let _ = fs::remove_file(output);
                    return Err(RpcError::with_data(
                        ErrorCode::PipelineFailed as i32,
                        ErrorCode::PipelineFailed.message(),
                        serde_json::json!({ "error": err.error().to_string() }),
                    ));
                }
            }
            None => {
                let _ = pipeline.set_state(gst::State::Null);
                let _ = fs::remove_file(output);
                return Err(RpcError::new(
                    ErrorCode::Internal as i32,
                    "timeout aguardando EOS da muxagem do clipe",
                ));
            }
        }
    }

    let _ = pipeline.set_state(gst::State::Null);

    let bytes = fs::metadata(output)
        .map(|m| m.len())
        .map_err(|_| RpcError::from(ErrorCode::Internal))?;
    let _ = video_packets; // Mantém referência viva
    Ok(bytes)
}

enum MuxMsg {
    Packet(EncodedPacket),
    Pause,
    Resume,
    Stop,
}

pub struct LiveRecordMuxer {
    tx: Mutex<Option<SyncSender<MuxMsg>>>,
    worker: Mutex<Option<JoinHandle<Result<RecordStopResult, RpcError>>>>,
    start_time: Instant,
    output: PathBuf,
    encoder_name: String,
    format: ContainerFormat,
    bytes_written: Arc<AtomicU64>,
    last_error: Arc<Mutex<Option<String>>>,
    active: Arc<AtomicBool>,
    paused: AtomicBool,
    paused_total_ms: AtomicU64,
    pause_started_ms: AtomicU64,
}

impl LiveRecordMuxer {
    pub fn start(
        tracks: &[TrackId],
        format: ContainerFormat,
        output: PathBuf,
        encoder_name: String,
    ) -> Result<Self, RpcError> {
        validate_output(&output)?;

        let out_str = output.to_string_lossy();
        let mux_and_sink = match format {
            ContainerFormat::Mp4 => {
                format!(
                    "mp4mux fragment-duration=1000 name=mux ! filesink buffer-mode=unbuffered location=\"{out_str}\""
                )
            }
            ContainerFormat::Mkv => {
                format!(
                    "matroskamux min-cluster-duration=500000000 offset-to-zero=true name=mux ! filesink buffer-mode=unbuffered location=\"{out_str}\""
                )
            }
        };

        let mut parts = Vec::new();
        for track in tracks {
            let parser = match track {
                TrackId::Video => "h264parse",
                _ => match format {
                    ContainerFormat::Mp4 => "aacparse",
                    ContainerFormat::Mkv => "opusparse",
                },
            };
            parts.push(format!(
                "appsrc name={} is-live=true do-timestamp=false format=time max-bytes=4194304 ! {parser} ! queue max-size-time=1000000000 max-size-buffers=0 max-size-bytes=0 ! mux.",
                track.sink_name()
            ));
        }
        parts.push(mux_and_sink);

        let desc = parts.join(" ");
        let elem = gst::parse::launch(&desc).map_err(|e| {
            error!("Erro compilando pipeline de gravação contínua: {e}");
            RpcError::with_data(
                ErrorCode::PipelineFailed as i32,
                ErrorCode::PipelineFailed.message(),
                serde_json::json!({ "error": e.to_string() }),
            )
        })?;

        let pipeline = elem
            .dynamic_cast::<gst::Pipeline>()
            .map_err(|_| RpcError::from(ErrorCode::PipelineFailed))?;

        let (tx, rx) = sync_channel::<MuxMsg>(512);
        let bytes_written = Arc::new(AtomicU64::new(0));
        let last_error = Arc::new(Mutex::new(None));
        let active = Arc::new(AtomicBool::new(true));

        let bw_clone = Arc::clone(&bytes_written);
        let err_clone = Arc::clone(&last_error);
        let act_clone = Arc::clone(&active);
        let out_clone = output.clone();
        let track_list = tracks.to_vec();

        pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| RpcError::new(ErrorCode::PipelineFailed as i32, format!("{e:?}")))?;

        let worker = std::thread::spawn(move || {
            Self::worker_loop(
                pipeline, rx, track_list, out_clone, bw_clone, err_clone, act_clone,
            )
        });

        Ok(Self {
            tx: Mutex::new(Some(tx)),
            worker: Mutex::new(Some(worker)),
            start_time: Instant::now(),
            output,
            encoder_name,
            format,
            bytes_written,
            last_error,
            active,
            paused: AtomicBool::new(false),
            paused_total_ms: AtomicU64::new(0),
            pause_started_ms: AtomicU64::new(0),
        })
    }

    fn worker_loop(
        pipeline: gst::Pipeline,
        rx: Receiver<MuxMsg>,
        tracks: Vec<TrackId>,
        output: PathBuf,
        bytes_written: Arc<AtomicU64>,
        last_error: Arc<Mutex<Option<String>>>,
        active: Arc<AtomicBool>,
    ) -> Result<RecordStopResult, RpcError> {
        let mut appsrc_map = HashMap::new();
        let mut caps_set = HashSet::new();
        for track in &tracks {
            if let Some(elem) = pipeline.by_name(track.sink_name())
                && let Ok(appsrc) = elem.dynamic_cast::<AppSrc>()
            {
                appsrc_map.insert(*track, appsrc);
            }
        }

        let mut video_started = false;
        let mut track_origin_pts: HashMap<TrackId, gst::ClockTime> = HashMap::new();
        let start_instant = Instant::now();
        let mut paused_total = gst::ClockTime::ZERO;
        let mut pause_started: Option<Instant> = None;
        let mut fatal_error: Option<String> = None;
        let mut last_bus_check = Instant::now();

        loop {
            // O muxer não tem watch no próprio bus durante a gravação; erro do filesink
            // (ex.: disco cheio) só aparece aí — sem poll, a falha fica silenciosa
            if last_bus_check.elapsed() >= Duration::from_millis(500) {
                last_bus_check = Instant::now();
                let bus_error = pipeline.bus().and_then(|bus| {
                    bus.timed_pop_filtered(gst::ClockTime::ZERO, &[gst::MessageType::Error])
                        .and_then(|msg| match msg.view() {
                            gst::MessageView::Error(err) => Some(err.error().to_string()),
                            _ => None,
                        })
                });
                if let Some(err) = bus_error {
                    error!("Erro no pipeline de gravação: {err}");
                    *sync::lock(&last_error) = Some(err.clone());
                    fatal_error = Some(err);
                    break;
                }
            }

            let msg = match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match msg {
                MuxMsg::Packet(pkt) => {
                    if pause_started.is_some() {
                        continue;
                    }
                    if !video_started {
                        if pkt.is_video_keyframe() {
                            video_started = true;
                            info!("Gravação contínua alinhada em keyframe de vídeo");
                        } else {
                            continue;
                        }
                    }

                    let origin = *track_origin_pts
                        .entry(pkt.track)
                        .or_insert_with(|| pkt.pts().unwrap_or(gst::ClockTime::ZERO));
                    // Desloca o rebase pelo tempo pausado para o arquivo ficar sem gap
                    let base = origin.saturating_add(paused_total);

                    if let Some(appsrc) = appsrc_map.get(&pkt.track) {
                        if caps_set.insert(pkt.track) {
                            appsrc.set_caps(Some(&pkt.caps));
                        }

                        if let Some(buf) = rebase_buffer(&pkt, base) {
                            let _ = appsrc.push_buffer(buf);
                        }
                    }

                    if let Ok(meta) = fs::metadata(&output) {
                        bytes_written.store(meta.len(), Ordering::Relaxed);
                    }
                }
                MuxMsg::Pause => {
                    pause_started = Some(Instant::now());
                }
                MuxMsg::Resume => {
                    if let Some(t) = pause_started.take() {
                        paused_total = paused_total.saturating_add(gst::ClockTime::from_mseconds(
                            t.elapsed().as_millis() as u64,
                        ));
                    }
                }
                MuxMsg::Stop => {
                    if let Some(t) = pause_started.take() {
                        paused_total = paused_total.saturating_add(gst::ClockTime::from_mseconds(
                            t.elapsed().as_millis() as u64,
                        ));
                    }
                    break;
                }
            }
        }

        // Finaliza gravação enviando EOS em cada appsrc
        if fatal_error.is_none() {
            for appsrc in appsrc_map.values() {
                let _ = appsrc.end_of_stream();
            }

            if let Some(bus) = pipeline.bus() {
                let msg = bus.timed_pop_filtered(
                    gst::ClockTime::from_seconds(5),
                    &[gst::MessageType::Eos, gst::MessageType::Error],
                );
                if let Some(msg) = msg
                    && let gst::MessageView::Error(err) = msg.view()
                {
                    let err_msg = err.error().to_string();
                    error!("Erro no bus durante encerramento de gravação: {err_msg}");
                    *sync::lock(&last_error) = Some(err_msg.clone());
                    fatal_error = Some(err_msg);
                }
            }
        }

        let _ = pipeline.set_state(gst::State::Null);
        active.store(false, Ordering::Relaxed);

        let final_bytes = fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
        bytes_written.store(final_bytes, Ordering::Relaxed);
        let duration_ms =
            (start_instant.elapsed().as_millis() as u64).saturating_sub(paused_total.mseconds());

        match fatal_error {
            Some(err) => Err(RpcError::new(
                ErrorCode::PipelineFailed as i32,
                format!("falha na gravação: {err}"),
            )),
            None => Ok(RecordStopResult {
                path: output,
                duration_ms,
                bytes_written: final_bytes,
            }),
        }
    }

    pub fn push(&self, packet: &EncodedPacket) {
        if !self.active.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed) {
            return;
        }
        if let Some(ref tx) = *sync::lock(&self.tx) {
            match tx.try_send(MuxMsg::Packet(packet.clone())) {
                Ok(_) => {}
                Err(TrySendError::Full(_)) => {
                    warn!("Fila de gravação cheia (disco lento); sinalizando parada");
                    *sync::lock(&self.last_error) =
                        Some("Fila de gravação cheia (disco lento)".into());
                    self.active.store(false, Ordering::Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.active.store(false, Ordering::Relaxed);
                }
            }
        }
    }

    /// Alterna pausa/retomada; devolve o novo estado.
    pub fn toggle_pause(&self) -> bool {
        if !self.active.load(Ordering::Relaxed) {
            return self.paused.load(Ordering::Relaxed);
        }
        let now_ms = self.start_time.elapsed().as_millis() as u64;
        let (msg, new_state) = if self.paused.load(Ordering::Relaxed) {
            let started = self.pause_started_ms.swap(0, Ordering::Relaxed);
            self.paused_total_ms
                .fetch_add(now_ms.saturating_sub(started), Ordering::Relaxed);
            self.paused.store(false, Ordering::Relaxed);
            (MuxMsg::Resume, false)
        } else {
            self.pause_started_ms.store(now_ms, Ordering::Relaxed);
            self.paused.store(true, Ordering::Relaxed);
            (MuxMsg::Pause, true)
        };
        if let Some(ref tx) = *sync::lock(&self.tx) {
            let _ = tx.try_send(msg);
        }
        new_state
    }

    pub fn status(
        &self,
    ) -> (
        u64,
        u64,
        PathBuf,
        String,
        ContainerFormat,
        Option<String>,
        bool,
    ) {
        let paused_total = self.paused_total_ms.load(Ordering::Relaxed);
        let paused = self.paused.load(Ordering::Relaxed);
        let elapsed_ms = self.start_time.elapsed().as_millis() as u64;
        let live_pause_ms = if paused {
            elapsed_ms.saturating_sub(self.pause_started_ms.load(Ordering::Relaxed))
        } else {
            0
        };
        let duration_ms = elapsed_ms.saturating_sub(paused_total + live_pause_ms);
        let bytes = self.bytes_written.load(Ordering::Relaxed);
        let err = sync::lock(&self.last_error).take();
        (
            duration_ms,
            bytes,
            self.output.clone(),
            self.encoder_name.clone(),
            self.format,
            err,
            paused,
        )
    }

    pub async fn stop(&self) -> Result<RecordStopResult, RpcError> {
        if let Some(tx) = sync::lock(&self.tx).take() {
            let _ = tx.send(MuxMsg::Stop);
        }
        let worker = sync::lock(&self.worker).take();
        if let Some(worker) = worker {
            tokio::task::spawn_blocking(move || worker.join().map_err(|_| ErrorCode::Internal)?)
                .await
                .map_err(|_| RpcError::from(ErrorCode::Internal))?
        } else {
            Err(ErrorCode::NotRecording.into())
        }
    }
}
