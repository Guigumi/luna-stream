use gstreamer as gst;
use luna_stream_proto::{
    AudioConfig, ContainerFormat, EncoderInfo, NoiseSuppression, QualityPreset, SystemAudioMode,
    VideoRecordConfig,
};
#[cfg(unix)]
use std::os::fd::RawFd;

use crate::replay_buffer::TrackId;

#[derive(Debug, Clone)]
pub enum VideoSource {
    #[cfg(unix)]
    PipeWire {
        fd: RawFd,
        node_id: u32,
    },
    #[cfg(windows)]
    PipeWire {
        handle: usize,
        node_id: u32,
    },
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSourceKind {
    PipeWire,
    Test,
}

/// Sonda o encoder AAC mais adequado disponível no sistema (`fdkaacenc` ou `avenc_aac`).
pub fn select_aac_encoder() -> &'static str {
    if gstreamer::ElementFactory::find("fdkaacenc").is_some() {
        "fdkaacenc"
    } else {
        "avenc_aac"
    }
}

fn preset_qp(quality: QualityPreset) -> u32 {
    match quality {
        QualityPreset::Ultra => 18,
        QualityPreset::High => 23,
        QualityPreset::Medium => 28,
        QualityPreset::Low => 33,
    }
}

fn preset_bitrate_kbps(quality: QualityPreset) -> u32 {
    match quality {
        QualityPreset::Ultra => 15_000,
        QualityPreset::High => 8_000,
        QualityPreset::Medium => 4_500,
        QualityPreset::Low => 2_500,
    }
}

fn audio_track_appsink(
    format: ContainerFormat,
    bitrate: u32,
    is_stereo: bool,
    sink_name: &str,
) -> String {
    let channels_cap = if is_stereo {
        " ! audio/x-raw,channels=2"
    } else {
        ""
    };
    match format {
        ContainerFormat::Mp4 => {
            let aac = select_aac_encoder();
            format!(
                "! audioconvert ! audioresample{channels_cap} ! {aac} bitrate={bitrate} ! aacparse ! audio/mpeg,mpegversion=4,stream-format=raw ! appsink name={sink_name} sync=false emit-signals=false max-buffers=100 drop=true"
            )
        }
        ContainerFormat::Mkv => {
            format!(
                "! audioconvert ! audioresample{channels_cap} ! opusenc bitrate={bitrate} ! opusparse ! audio/x-opus ! appsink name={sink_name} sync=false emit-signals=false max-buffers=100 drop=true"
            )
        }
    }
}

fn video_source_part(video_src: &VideoSource) -> String {
    match video_src {
        VideoSource::Test => "videotestsrc is-live=true pattern=ball".to_string(),
        #[cfg(unix)]
        VideoSource::PipeWire { fd, node_id } => {
            format!(
                "pipewiresrc fd={fd} path={node_id} do-timestamp=true keepalive-time=1000 always-copy=false"
            )
        }
        #[cfg(windows)]
        VideoSource::PipeWire { handle: _, node_id } => {
            format!(
                "wgcsrc handle={node_id} do-timestamp=true keepalive-time=1000 always-copy=false"
            )
        }
    }
}

fn video_encoder_part(enc: &EncoderInfo, fps: u32, video: &VideoRecordConfig) -> String {
    let gop = fps * 2;
    match enc.element.as_str() {
        "vah264enc" => {
            let scale_cap = match (video.width, video.height) {
                (Some(w), Some(h)) => {
                    format!(
                        "! vapostproc ! video/x-raw(memory:VAMemory),width={w},height={h},format=NV12"
                    )
                }
                _ => "! vapostproc ! video/x-raw(memory:VAMemory),format=NV12".to_string(),
            };

            let rate_ctl = if let Some(kbps) = video.bitrate_kbps {
                format!("rate-control=cbr bitrate={kbps}")
            } else {
                let qp = preset_qp(video.quality);
                format!("rate-control=cqp qpi={qp}")
            };

            format!("{scale_cap} ! vah264enc {rate_ctl} key-int-max={gop}")
        }
        "nvh264enc" => {
            let scale_cap = match (video.width, video.height) {
                (Some(w), Some(h)) => {
                    format!("! videoscale ! video/x-raw,width={w},height={h} ! videoconvert")
                }
                _ => "! videoconvert".to_string(),
            };
            let kbps = video
                .bitrate_kbps
                .unwrap_or_else(|| preset_bitrate_kbps(video.quality));
            format!("{scale_cap} ! nvh264enc preset=low-latency-hq bitrate={kbps} gop-size={gop}")
        }
        "vaapih264enc" => {
            let scale_cap = match (video.width, video.height) {
                (Some(w), Some(h)) => {
                    format!("! vaapipostproc ! video/x-raw(memory:VASurface),width={w},height={h}")
                }
                _ => "! vaapipostproc".to_string(),
            };
            let rate_ctl = if let Some(kbps) = video.bitrate_kbps {
                format!("rate-control=cbr bitrate={kbps}")
            } else {
                let qp = preset_qp(video.quality);
                format!("rate-control=cqp init-qp={qp}")
            };
            format!("{scale_cap} ! vaapih264enc {rate_ctl} keyframe-period={gop}")
        }
        "x264enc" => {
            let scale_cap = match (video.width, video.height) {
                (Some(w), Some(h)) => {
                    format!("! videoscale ! video/x-raw,width={w},height={h} ! videoconvert")
                }
                _ => "! videoconvert".to_string(),
            };
            let rate_ctl = if let Some(kbps) = video.bitrate_kbps {
                format!("bitrate={kbps}")
            } else {
                // x264enc nao suporta a propriedade "crf"; usa bitrate fixo em vez disso
                let kbps = preset_bitrate_kbps(video.quality);
                format!("bitrate={kbps}")
            };
            format!(
                "{scale_cap} ! x264enc tune=zerolatency speed-preset=veryfast {rate_ctl} key-int-max={gop}"
            )
        }
        _ => {
            let scale_cap = match (video.width, video.height) {
                (Some(w), Some(h)) => {
                    format!("! videoscale ! video/x-raw,width={w},height={h} ! videoconvert")
                }
                _ => "! videoconvert".to_string(),
            };
            let kbps = video
                .bitrate_kbps
                .unwrap_or_else(|| preset_bitrate_kbps(video.quality));
            let bps = kbps * 1000;
            format!("{scale_cap} ! openh264enc gop-size={gop} bitrate={bps}")
        }
    }
}

fn game_audio_source_part(audio_src: AudioSourceKind, audio: &AudioConfig) -> String {
    match audio_src {
        AudioSourceKind::Test => "audiotestsrc is-live=true freq=440".to_string(),

        AudioSourceKind::PipeWire => match audio.mode {
            SystemAudioMode::DesktopLoopback => {
                if let Some(sink) = audio.output_device.as_deref().filter(|s| !s.is_empty()) {
                    format!(
                        r#"pulsesrc client-name="luna-audio-game" device="{sink}.monitor" do-timestamp=true"#
                    )
                } else {
                    r#"pulsesrc client-name="luna-audio-game" do-timestamp=true"#.to_string()
                }
            }
            SystemAudioMode::Isolated => {
                r#"pulsesrc client-name="luna-audio-game" device="luna_game.monitor" do-timestamp=true"#.to_string()
            }
        },
    }
}

fn voice_audio_source_part(audio_src: AudioSourceKind) -> String {
    match audio_src {
        AudioSourceKind::Test => "audiotestsrc is-live=true freq=880".to_string(),

        AudioSourceKind::PipeWire => {
            r#"pulsesrc client-name="luna-audio-voice" device="luna_voice.monitor" do-timestamp=true"#
                .to_string()
        }
    }
}

/// GStreamer >= 1.28 registra um elemento por plugin LADSPA instalado; o nome sai
/// do arquivo + descritor. Pacote Arch: noise-suppression-for-voice.
fn rnnoise_stereo_element() -> Option<&'static str> {
    const NAME: &str = "ladspa-librnnoise-ladspa-so-noise-suppressor-stereo";
    gst::ElementFactory::find(NAME).map(|_| NAME)
}

fn webrtcdsp_available() -> bool {
    gst::ElementFactory::find("webrtcdsp").is_some()
}

fn webrtcdsp_mic_part(level: &str) -> String {
    format!(
        " ! audio/x-raw,format=S16LE,channels=2 ! webrtcdsp echo-cancel=false noise-suppression=true noise-suppression-level={level} ! audioconvert"
    )
}

/// Fragmento de supressão de ruído só do mic: entra depois do audioresample e
/// antes do cap channels=2 da cadeia. Se o motor do modo não está instalado
/// nesta máquina, degrada para vazio — a gravação nunca falha por plugin ausente.
pub fn noise_suppression_mic_part(audio: &AudioConfig) -> String {
    match audio.noise_suppression {
        NoiseSuppression::Off => String::new(),
        NoiseSuppression::Light => {
            if webrtcdsp_available() {
                webrtcdsp_mic_part("moderate")
            } else {
                String::new()
            }
        }
        NoiseSuppression::Good => {
            if let Some(elem) = rnnoise_stereo_element() {
                format!(" ! audio/x-raw,format=F32LE,channels=2 ! {elem} ! audioconvert")
            } else if webrtcdsp_available() {
                webrtcdsp_mic_part("very-high")
            } else {
                String::new()
            }
        }
    }
}

fn mic_audio_source_part(audio_src: AudioSourceKind, audio: &AudioConfig) -> String {
    match audio_src {
        AudioSourceKind::Test => "audiotestsrc is-live=true freq=1320".to_string(),

        AudioSourceKind::PipeWire => {
            if let Some(dev) = audio.mic_device.as_deref() {
                format!(r#"pulsesrc client-name="luna-audio-mic" device="{dev}" do-timestamp=true"#)
            } else {
                r#"pulsesrc client-name="luna-audio-mic" do-timestamp=true"#.to_string()
            }
        }
    }
}

/// A separação de voz depende do null-sink `luna_voice`, que só o modo
/// Isolated carrega (via router); em DesktopLoopback o áudio do desktop,
/// incluindo chamadas, já entra pelo loopback.
fn voice_track_requested(audio: &AudioConfig) -> bool {
    audio.voice && audio.mode == SystemAudioMode::Isolated
}

/// Trilhas de áudio que um AudioConfig exige: mix + as isoladas quando
/// `separate_tracks`. Fonte única da verdade — usada tanto pela geração do
/// pipeline quanto pelas validações de sessão compartilhada.
pub fn audio_tracks_for(audio: &AudioConfig) -> Vec<TrackId> {
    let mut tracks = Vec::new();
    if audio.game || audio.voice || audio.microphone {
        tracks.push(TrackId::AudioMix);
        if audio.separate_tracks {
            if audio.game {
                tracks.push(TrackId::AudioGame);
            }
            if voice_track_requested(audio) {
                tracks.push(TrackId::AudioVoice);
            }
            if audio.microphone {
                tracks.push(TrackId::AudioMic);
            }
        }
    }
    tracks
}

pub fn describe_producer(
    video_src: &VideoSource,
    enc: &EncoderInfo,
    fps: u32,
    video: &VideoRecordConfig,
    audio: &AudioConfig,
    audio_src: AudioSourceKind,
    format: ContainerFormat,
) -> (String, Vec<TrackId>) {
    let src_part = video_source_part(video_src);
    let enc_part = video_encoder_part(enc, fps, video);

    let mut parts = Vec::new();
    let mut tracks = vec![TrackId::Video];
    let audio_tracks = audio_tracks_for(audio);

    parts.push(format!(
        "{src_part} ! videorate ! video/x-raw,framerate={fps}/1 {enc_part} ! h264parse config-interval=-1 ! video/x-h264,stream-format=avc,alignment=au ! appsink name=vsink sync=false emit-signals=false max-buffers=60 drop=true"
    ));

    if !audio_tracks.is_empty() {
        tracks.extend(audio_tracks);
        let mix_sink = audio_track_appsink(format, 192000, true, "asink_mix");
        parts.push(format!("audiomixer name=mix latency=20000000 {mix_sink}"));

        if audio.game {
            let game_src = game_audio_source_part(audio_src, audio);
            if audio.separate_tracks {
                let track_sink = audio_track_appsink(format, 128000, true, "asink_game");
                parts.push(format!(
                    "{game_src} ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! tee name=t_game"
                ));
                parts.push("t_game. ! queue ! mix.".to_string());
                parts.push(format!(
                    "t_game. ! queue max-size-time=1000000000 max-size-buffers=0 max-size-bytes=0 {track_sink}"
                ));
            } else {
                parts.push(format!(
                    "{game_src} ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! queue ! mix."
                ));
            }
        }

        if voice_track_requested(audio) {
            let voice_src = voice_audio_source_part(audio_src);
            if audio.separate_tracks {
                let track_sink = audio_track_appsink(format, 128000, true, "asink_voice");
                parts.push(format!(
                    "{voice_src} ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! tee name=t_voice"
                ));
                parts.push("t_voice. ! queue ! mix.".to_string());
                parts.push(format!(
                    "t_voice. ! queue max-size-time=1000000000 max-size-buffers=0 max-size-bytes=0 {track_sink}"
                ));
            } else {
                parts.push(format!(
                    "{voice_src} ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! queue ! mix."
                ));
            }
        }

        if audio.microphone {
            let mic_src = mic_audio_source_part(audio_src, audio);
            if audio.separate_tracks {
                let track_sink = audio_track_appsink(format, 96000, false, "asink_mic");
                let ns = noise_suppression_mic_part(audio);
                parts.push(format!(
                    "{mic_src} ! audioconvert ! audioresample{ns} ! audio/x-raw,channels=2 ! tee name=t_mic"
                ));
                parts.push("t_mic. ! queue ! mix.".to_string());
                parts.push(format!(
                    "t_mic. ! queue max-size-time=1000000000 max-size-buffers=0 max-size-bytes=0 {track_sink}"
                ));
            } else {
                let ns = noise_suppression_mic_part(audio);
                parts.push(format!(
                    "{mic_src} ! audioconvert ! audioresample{ns} ! audio/x-raw,channels=2 ! queue ! mix."
                ));
            }
        }
    }

    (parts.join(" "), tracks)
}
