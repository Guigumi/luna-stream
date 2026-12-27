use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::AppSink;
use gstreamer_pbutils::Discoverer;
use gstreamer_pbutils::prelude::*;
use luna_stream_proto::{
    AudioConfig, Codec, ContainerFormat, EncoderInfo, EncoderKind, ErrorCode, NoiseSuppression,
    SystemAudioMode, VideoRecordConfig,
};
use luna_streamd::muxer::{LiveRecordMuxer, validate_output, write_clip_offline};
use luna_streamd::pipeline::{AudioSourceKind, VideoSource, describe_producer};
use luna_streamd::replay_buffer::{EncodedPacket, GopSegment, ReplayRingBuffer, TrackId};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn sw_enc() -> EncoderInfo {
    EncoderInfo {
        element: "openh264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    }
}

#[test]
fn validate_output_rejects_quote_in_path() {
    // Aspa quebraria a string do pipeline (location="{path}"); deve ser rejeitada aqui
    let dir = tempdir().unwrap();
    let out = dir.path().join("clip\" ! fakesink name=x.mkv");
    let err = validate_output(&out).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidParams as i32);
}

#[test]
fn validate_output_rejects_existing_file() {
    let dir = tempdir().unwrap();
    let out = dir.path().join("exists.mkv");
    std::fs::write(&out, b"content").unwrap();
    let err = validate_output(&out).unwrap_err();
    assert_eq!(err.code, 1003); // OutputExists
    assert_eq!(std::fs::read(&out).unwrap(), b"content");
}

#[test]
fn validate_output_rejects_missing_dir() {
    let out = std::path::PathBuf::from("/nao/existe_mesmo/rec.mkv");
    let err = validate_output(&out).unwrap_err();
    assert_eq!(err.code, 1004); // OutputNotWritable
}

#[tokio::test]
async fn test_write_clip_offline_under_one_second() {
    tokio::time::timeout(Duration::from_secs(20), async {
        gst::init().unwrap();
        let dir = tempdir().unwrap();
        let clip_path = dir.path().join("clip_fast.mp4");

        let audio = AudioConfig {
            mode: SystemAudioMode::Isolated,
            game: true,
            voice: true,
            microphone: true,
            mic_device: None,
            output_device: None,
            separate_tracks: true,
            noise_suppression: NoiseSuppression::Off,
        };

        let (desc, tracks) = describe_producer(
            &VideoSource::Test,
            &sw_enc(),
            30,
            &VideoRecordConfig::default(),
            &audio,
            AudioSourceKind::Test,
            ContainerFormat::Mp4,
        );

        let elem = gst::parse::launch(&desc).unwrap();
        let pipeline = elem.dynamic_cast::<gst::Pipeline>().unwrap();

        let ring_buffer = Arc::new(Mutex::new(ReplayRingBuffer::new(
            Duration::from_secs(10),
            50 * 1024 * 1024,
        )));

        for track in &tracks {
            let sink_elem = pipeline.by_name(track.sink_name()).unwrap();
            let appsink = sink_elem.dynamic_cast::<AppSink>().unwrap();
            let rb = Arc::clone(&ring_buffer);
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
                            rb.lock().unwrap().push(pkt);
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }

        pipeline.set_state(gst::State::Playing).unwrap();
        tokio::time::sleep(Duration::from_millis(2500)).await;

        let snapshot = ring_buffer.lock().unwrap().snapshot(None).unwrap();

        let t0 = Instant::now();
        let bytes_written = tokio::task::spawn_blocking(move || {
            write_clip_offline(snapshot, ContainerFormat::Mp4, &clip_path)
        })
        .await
        .unwrap()
        .unwrap();

        let elapsed = t0.elapsed();
        assert!(
            elapsed < Duration::from_millis(1000),
            "Escrita de clipe demorou {elapsed:?}, deve ser < 1s"
        );
        assert!(bytes_written > 0);

        let _ = pipeline.set_state(gst::State::Null);

        let discoverer = Discoverer::new(gst::ClockTime::from_seconds(5)).unwrap();
        let uri = format!("file://{}", dir.path().join("clip_fast.mp4").display());
        let info = discoverer.discover_uri(&uri).unwrap();
        assert_eq!(info.video_streams().len(), 1);
        assert_eq!(info.audio_streams().len(), 4);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn test_write_clip_offline_with_empty_track_does_not_hang() {
    tokio::time::timeout(Duration::from_secs(10), async {
        gst::init().unwrap();
        let dir = tempdir().unwrap();
        let clip_path = dir.path().join("clip_partial.mp4");

        // Monta um snapshot artificial onde AudioVoice está ausente
        let mut vbuf = gst::Buffer::with_size(1000).unwrap();
        {
            let b = vbuf.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_mseconds(0));
        }
        let vcaps = gst::Caps::builder("video/x-h264").build();
        let vpkt = EncodedPacket {
            track: TrackId::Video,
            buffer: vbuf,
            caps: vcaps,
        };

        let mut abuf = gst::Buffer::with_size(200).unwrap();
        {
            let b = abuf.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_mseconds(0));
        }
        let acaps = gst::Caps::builder("audio/mpeg")
            .field("mpegversion", 4i32)
            .field("stream-format", "raw")
            .build();
        let apkt = EncodedPacket {
            track: TrackId::AudioMix,
            buffer: abuf,
            caps: acaps,
        };

        let seg = GopSegment {
            seq: 1,
            start_pts: gst::ClockTime::from_mseconds(0),
            end_pts: gst::ClockTime::from_mseconds(1000),
            packets: vec![vpkt, apkt],
            bytes: 1200,
        };

        let snap = luna_streamd::replay_buffer::ClipSnapshot {
            segments: vec![seg],
            start_pts: gst::ClockTime::from_mseconds(0),
            end_pts: gst::ClockTime::from_mseconds(1000),
            total_bytes: 1200,
            end_gop_seq: 1,
        };

        let res = tokio::task::spawn_blocking(move || {
            write_clip_offline(snap, ContainerFormat::Mp4, &clip_path)
        })
        .await
        .unwrap();

        // Dados sintéticos são inválidos: a muxagem deve falhar explícito, nunca "salvar" clip quebrado
        assert!(res.is_err());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn test_live_record_muxer_pause_excludes_paused_time() {
    tokio::time::timeout(Duration::from_secs(25), async {
        gst::init().unwrap();
        let dir = tempdir().unwrap();
        let out_path = dir.path().join("live_record_pause.mp4");

        let audio = AudioConfig {
            mode: SystemAudioMode::Isolated,
            game: true,
            voice: false,
            microphone: false,
            mic_device: None,
            output_device: None,
            separate_tracks: false,
            noise_suppression: NoiseSuppression::Off,
        };

        let (desc, tracks) = describe_producer(
            &VideoSource::Test,
            &sw_enc(),
            30,
            &VideoRecordConfig::default(),
            &audio,
            AudioSourceKind::Test,
            ContainerFormat::Mp4,
        );

        let elem = gst::parse::launch(&desc).unwrap();
        let pipeline = elem.dynamic_cast::<gst::Pipeline>().unwrap();

        let muxer = Arc::new(
            LiveRecordMuxer::start(
                &tracks,
                ContainerFormat::Mp4,
                out_path.clone(),
                "openh264enc".into(),
            )
            .unwrap(),
        );

        for track in &tracks {
            let sink_elem = pipeline.by_name(track.sink_name()).unwrap();
            let appsink = sink_elem.dynamic_cast::<AppSink>().unwrap();
            let mux = Arc::clone(&muxer);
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
                            mux.push(&pkt);
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }

        pipeline.set_state(gst::State::Playing).unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await;

        // Pausa por ~1s: packets continuam chegando mas devem ser descartados
        assert!(muxer.toggle_pause());
        assert!(muxer.status().6, "paused deve ser true após toggle");
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert!(!muxer.toggle_pause());
        assert!(!muxer.status().6, "paused deve ser false após retomar");

        tokio::time::sleep(Duration::from_millis(800)).await;

        // Duração gravada exclui a pausa: ~2s gravados em ~3s de relógio
        let status = muxer.status();
        let duration_ms = status.0;
        assert!(
            duration_ms >= 1500,
            "duration_ms {duration_ms} deve cobrir o tempo gravado"
        );
        assert!(
            duration_ms <= 2600,
            "duration_ms {duration_ms} não deve incluir o tempo de pausa"
        );

        let stop_res = muxer.stop().await.unwrap();
        assert!(stop_res.bytes_written > 0);

        let _ = pipeline.set_state(gst::State::Null);

        let discoverer = Discoverer::new(gst::ClockTime::from_seconds(5)).unwrap();
        let uri = format!("file://{}", out_path.display());
        let info = discoverer.discover_uri(&uri).unwrap();
        assert_eq!(info.video_streams().len(), 1);
        assert_eq!(info.audio_streams().len(), 1);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn test_live_record_muxer_lifecycle() {
    tokio::time::timeout(Duration::from_secs(20), async {
        gst::init().unwrap();
        let dir = tempdir().unwrap();
        let out_path = dir.path().join("live_record.mp4");

        let audio = AudioConfig {
            mode: SystemAudioMode::Isolated,
            game: true,
            voice: false,
            microphone: false,
            mic_device: None,
            output_device: None,
            separate_tracks: false,
            noise_suppression: NoiseSuppression::Off,
        };

        let (desc, tracks) = describe_producer(
            &VideoSource::Test,
            &sw_enc(),
            30,
            &VideoRecordConfig::default(),
            &audio,
            AudioSourceKind::Test,
            ContainerFormat::Mp4,
        );

        let elem = gst::parse::launch(&desc).unwrap();
        let pipeline = elem.dynamic_cast::<gst::Pipeline>().unwrap();

        let muxer = Arc::new(
            LiveRecordMuxer::start(
                &tracks,
                ContainerFormat::Mp4,
                out_path.clone(),
                "openh264enc".into(),
            )
            .unwrap(),
        );

        for track in &tracks {
            let sink_elem = pipeline.by_name(track.sink_name()).unwrap();
            let appsink = sink_elem.dynamic_cast::<AppSink>().unwrap();
            let mux = Arc::clone(&muxer);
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
                            mux.push(&pkt);
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }

        pipeline.set_state(gst::State::Playing).unwrap();
        tokio::time::sleep(Duration::from_millis(2200)).await;

        let status = muxer.status();
        assert!(status.0 >= 1000, "duration_ms deve ser >= 1000");

        let stop_res = muxer.stop().await.unwrap();

        assert_eq!(stop_res.path, out_path);
        assert!(stop_res.bytes_written > 0);

        let _ = pipeline.set_state(gst::State::Null);

        let discoverer = Discoverer::new(gst::ClockTime::from_seconds(5)).unwrap();
        let uri = format!("file://{}", out_path.display());
        let info = discoverer.discover_uri(&uri).unwrap();
        assert_eq!(info.video_streams().len(), 1);
        assert_eq!(info.audio_streams().len(), 1);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn test_live_record_muxer_mkv_opus_tracks() {
    tokio::time::timeout(Duration::from_secs(20), async {
        gst::init().unwrap();
        let dir = tempdir().unwrap();
        let out_path = dir.path().join("live_record.mkv");

        let audio = AudioConfig {
            mode: SystemAudioMode::Isolated,
            game: true,
            voice: true,
            microphone: true,
            mic_device: None,
            output_device: None,
            separate_tracks: true,
            noise_suppression: NoiseSuppression::Off,
        };

        let (desc, tracks) = describe_producer(
            &VideoSource::Test,
            &sw_enc(),
            30,
            &VideoRecordConfig::default(),
            &audio,
            AudioSourceKind::Test,
            ContainerFormat::Mkv,
        );

        let elem = gst::parse::launch(&desc).unwrap();
        let pipeline = elem.dynamic_cast::<gst::Pipeline>().unwrap();

        let muxer = Arc::new(
            LiveRecordMuxer::start(
                &tracks,
                ContainerFormat::Mkv,
                out_path.clone(),
                "openh264enc".into(),
            )
            .unwrap(),
        );

        for track in &tracks {
            let sink_elem = pipeline.by_name(track.sink_name()).unwrap();
            let appsink = sink_elem.dynamic_cast::<AppSink>().unwrap();
            let mux = Arc::clone(&muxer);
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
                            mux.push(&pkt);
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }

        pipeline.set_state(gst::State::Playing).unwrap();
        tokio::time::sleep(Duration::from_millis(2200)).await;

        let stop_res = muxer.stop().await.unwrap();
        assert!(stop_res.bytes_written > 0);

        let _ = pipeline.set_state(gst::State::Null);

        let discoverer = Discoverer::new(gst::ClockTime::from_seconds(5)).unwrap();
        let uri = format!("file://{}", out_path.display());
        let info = discoverer.discover_uri(&uri).unwrap();
        assert_eq!(info.video_streams().len(), 1);
        let audio_streams = info.audio_streams();
        assert_eq!(
            audio_streams.len(),
            4,
            "deve conter mix + game + voice + mic em Opus"
        );
        for s in audio_streams {
            assert_eq!(
                s.caps().unwrap().structure(0).unwrap().name(),
                "audio/x-opus"
            );
        }
    })
    .await
    .unwrap();
}
