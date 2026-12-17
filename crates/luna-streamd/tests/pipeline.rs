use gstreamer::prelude::*;
use luna_stream_proto::{
    AudioConfig, Codec, ContainerFormat, EncoderInfo, EncoderKind, NoiseSuppression,
    VideoRecordConfig,
};
use luna_streamd::pipeline::{
    AudioSourceKind, VideoSource, describe, describe_record, noise_suppression_mic_part,
};
use std::path::Path;

#[test]
fn test_source_with_vaapi() {
    let enc = EncoderInfo {
        element: "vah264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Hardware,
    };
    let desc = describe(&VideoSource::Test, &enc, 60, Path::new("/tmp/a.mkv"));
    assert!(desc.contains("videotestsrc is-live=true"));
    assert!(desc.contains("framerate=60/1"));
    assert!(desc.contains("vah264enc"));
    assert!(desc.contains("key-int-max=120"));
    assert!(desc.ends_with(r#"filesink buffer-mode=unbuffered location="/tmp/a.mkv""#));
}

#[test]
fn pipewire_source() {
    let enc = EncoderInfo {
        element: "openh264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    };
    let src = VideoSource::PipeWire { fd: 9, node_id: 42 };
    let desc = describe(&src, &enc, 30, Path::new("/tmp/out.mkv"));
    assert!(desc.contains("pipewiresrc fd=9 path=42"));
    assert!(desc.contains("openh264enc gop-size=60"));
}

fn test_enc() -> EncoderInfo {
    EncoderInfo {
        element: "x264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    }
}

fn record_desc_with(mode: NoiseSuppression) -> String {
    gstreamer::init().unwrap();
    let audio = AudioConfig {
        noise_suppression: mode,
        ..Default::default()
    };
    describe_record(
        &VideoSource::Test,
        &test_enc(),
        30,
        &VideoRecordConfig::default(),
        &audio,
        AudioSourceKind::Test,
        ContainerFormat::Mp4,
        Path::new("/tmp/ns.mp4"),
    )
}

fn has_element(name: &str) -> bool {
    gstreamer::init().unwrap();
    gstreamer::ElementFactory::find(name).is_some()
}

#[test]
fn mic_fragment_off_is_empty() {
    assert_eq!(noise_suppression_mic_part(&AudioConfig::default()), "");
}

#[test]
fn mic_fragment_light_is_webrtcdsp_moderate() {
    gstreamer::init().unwrap();
    let frag = noise_suppression_mic_part(&AudioConfig {
        noise_suppression: NoiseSuppression::Light,
        ..Default::default()
    });
    if has_element("webrtcdsp") {
        assert!(
            frag.contains(
                "webrtcdsp echo-cancel=false noise-suppression=true noise-suppression-level=moderate"
            ),
            "fragmento inesperado: {frag}"
        );
    } else {
        assert_eq!(frag, "", "Light deve degradar para vazio sem webrtcdsp");
    }
}

#[test]
fn mic_fragment_good_uses_rnnoise_or_fallback() {
    gstreamer::init().unwrap();
    let frag = noise_suppression_mic_part(&AudioConfig {
        noise_suppression: NoiseSuppression::Good,
        ..Default::default()
    });
    if has_element("ladspa-librnnoise-ladspa-so-noise-suppressor-stereo") {
        assert!(
            frag.contains("ladspa-librnnoise-ladspa-so-noise-suppressor-stereo"),
            "fragmento inesperado: {frag}"
        );
    } else if has_element("webrtcdsp") {
        assert!(
            frag.contains("noise-suppression-level=very-high"),
            "fragmento inesperado: {frag}"
        );
    } else {
        assert_eq!(frag, "", "Good deve degradar para vazio sem nenhum motor");
    }
}

#[test]
fn noise_suppression_applies_only_to_mic_track() {
    let desc = record_desc_with(NoiseSuppression::Light);
    let expected = if has_element("webrtcdsp") { 1 } else { 0 };
    assert_eq!(
        desc.matches("webrtcdsp").count(),
        expected,
        "webrtcdsp deve aparecer só no ramo do mic: {desc}"
    );
}

#[test]
fn noise_suppression_off_keeps_pipeline_clean() {
    let desc = record_desc_with(NoiseSuppression::Off);
    assert!(!desc.contains("webrtcdsp") && !desc.contains("ladspa-"));
}

#[test]
fn noise_suppression_fragment_plays_headless() {
    gstreamer::init().unwrap();
    for mode in [
        NoiseSuppression::Off,
        NoiseSuppression::Light,
        NoiseSuppression::Good,
    ] {
        let frag = noise_suppression_mic_part(&AudioConfig {
            noise_suppression: mode,
            ..Default::default()
        });
        let desc = format!(
            "audiotestsrc is-live=false num-buffers=30 ! audioconvert ! audioresample{frag} ! audio/x-raw,channels=2 ! fakesink"
        );
        let elem = gstreamer::parse::launch(&desc)
            .unwrap_or_else(|e| panic!("pipeline inválido para {mode:?}: {e}: {desc}"));
        let pipeline = elem
            .dynamic_cast::<gstreamer::Pipeline>()
            .unwrap_or_else(|e| panic!("não virou Pipeline para {mode:?}: {e:?}"));
        pipeline
            .set_state(gstreamer::State::Playing)
            .unwrap_or_else(|e| panic!("state change falhou para {mode:?}: {e:?}"));
        let msg = pipeline.bus().unwrap().timed_pop_filtered(
            gstreamer::ClockTime::from_seconds(10),
            &[gstreamer::MessageType::Eos, gstreamer::MessageType::Error],
        );
        match msg {
            Some(m) => {
                if let gstreamer::MessageView::Error(err) = m.view() {
                    panic!("erro no pipeline {mode:?}: {}", err.error());
                }
            }
            None => panic!("sem EOS para {mode:?}"),
        }
        let _ = pipeline.set_state(gstreamer::State::Null);
    }
}

#[test]
fn path_with_spaces_quoted() {
    let enc = EncoderInfo {
        element: "x264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    };
    let desc = describe(
        &VideoSource::Test,
        &enc,
        60,
        Path::new("/tmp/meu clipe.mkv"),
    );
    assert!(desc.ends_with(r#"filesink buffer-mode=unbuffered location="/tmp/meu clipe.mkv""#));
}
