use gstreamer as gst;
use gstreamer_pbutils::Discoverer;
use luna_stream_proto::{Codec, EncoderInfo, EncoderKind};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::process::Command;
use std::time::Duration;
use tempfile::tempdir;

fn test_encoder() -> EncoderInfo {
    // No runner do GitHub Actions o openh264enc quebra (cmInitParaError); o
    // x264enc (software, via gstreamer1.0-plugins-ugly) funciona nos dois ambientes
    for name in ["x264enc", "openh264enc"] {
        if gst::ElementFactory::find(name).is_some() {
            eprintln!("[crash_test] encoder escolhido: {name}");
            return EncoderInfo {
                element: name.to_string(),
                codec: Codec::H264,
                kind: EncoderKind::Software,
            };
        }
    }
    EncoderInfo {
        element: "openh264enc".to_string(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    }
}

fn enc_part(enc: &EncoderInfo) -> String {
    // x264enc precisa de tune=zerolatency (senao o lookahead segura os frames);
    // openh264enc usa gop-size
    if enc.element == "x264enc" {
        "x264enc tune=zerolatency speed-preset=veryfast key-int-max=60".to_string()
    } else {
        "openh264enc gop-size=60".to_string()
    }
}

#[tokio::test]
async fn test_clusterized_mkv_resists_sigkill() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let out = dir.path().join("crash_test.mkv");

    let enc = test_encoder();
    // Topologia espelha a gravação MKV de produção: mix + game + mic em Opus,
    // matroskamux clusterizado e filesink unbuffered.
    let desc = format!(
        "videotestsrc is-live=true pattern=ball ! videorate ! video/x-raw,framerate=30/1 ! videoconvert ! {enc} ! h264parse ! queue ! mux. \
         audiomixer name=mix latency=20000000 ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! opusenc bitrate=192000 ! opusparse ! queue ! mux. \
         audiotestsrc is-live=true freq=440 ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! tee name=t_game ! queue ! mix. \
         t_game. ! queue max-size-time=1000000000 max-size-buffers=0 max-size-bytes=0 ! opusenc bitrate=128000 ! opusparse ! queue ! mux. \
         audiotestsrc is-live=true freq=1320 ! audioconvert ! audioresample ! audio/x-raw,channels=2 ! tee name=t_mic ! queue ! mix. \
         t_mic. ! queue max-size-time=1000000000 max-size-buffers=0 max-size-bytes=0 ! opusenc bitrate=96000 ! opusparse ! queue ! mux. \
         matroskamux min-cluster-duration=500000000 offset-to-zero=true name=mux ! filesink buffer-mode=unbuffered location=\"{}\"",
        out.to_str().unwrap(),
        enc = enc_part(&enc)
    );

    let mut child = Command::new("bash")
        .arg("-c")
        .arg(format!("exec gst-launch-1.0 {desc}"))
        .spawn()
        .expect("spawn gst-launch");

    // Grava por 2.5 segundos
    tokio::time::sleep(Duration::from_millis(2500)).await;

    // SIGKILL
    let pid = Pid::from_raw(child.id() as i32);
    let _ = kill(pid, Signal::SIGKILL);
    let _ = child.wait();

    assert!(out.exists(), "arquivo mkv deve existir");
    let metadata = std::fs::metadata(&out).expect("metadata");
    assert!(
        metadata.len() > 10_000,
        "arquivo mkv deve conter dados gravados: {} bytes",
        metadata.len()
    );

    // Valida com ffprobe que o container Matroska foi lido sem erros
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=nb_read_packets",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("exec ffprobe");

    assert!(
        probe.status.success(),
        "ffprobe deve ler MKV sem erro após SIGKILL: {}",
        String::from_utf8_lossy(&probe.stderr)
    );

    let packets_str = String::from_utf8_lossy(&probe.stdout);
    let packet_counts: Vec<u64> = packets_str
        .lines()
        .filter_map(|l| l.trim().parse::<u64>().ok())
        .collect();

    assert!(
        !packet_counts.is_empty(),
        "deve conter pacotes válidos nos clusters MKV"
    );
    assert!(
        packet_counts[0] >= 30,
        "deve conter pelo menos 1s de vídeo (>= 30 pacotes a 30fps), obtido: {:?}",
        packet_counts
    );

    let discoverer = Discoverer::new(gst::ClockTime::from_seconds(5)).expect("discoverer");
    let uri = format!("file://{}", out.to_str().unwrap());
    let info = discoverer
        .discover_uri(&uri)
        .expect("Discoverer deve inspecionar MKV após SIGKILL");

    assert_eq!(info.video_streams().len(), 1);
    assert_eq!(info.audio_streams().len(), 3);
}

#[tokio::test]
async fn test_live_record_muxer_resists_sigkill() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let out = dir.path().join("muxer_crash.mp4");

    let enc = test_encoder();
    let desc = format!(
        "videotestsrc is-live=true pattern=ball ! videorate ! video/x-raw,framerate=30/1 ! videoconvert ! {enc} ! h264parse ! queue ! mp4mux fragment-duration=1000 name=mux ! filesink buffer-mode=unbuffered location=\"{}\"",
        out.to_str().unwrap(),
        enc = enc_part(&enc)
    );

    let mut child = Command::new("bash")
        .arg("-c")
        .arg(format!("exec gst-launch-1.0 {desc}"))
        .spawn()
        .expect("spawn gst-launch");

    tokio::time::sleep(Duration::from_millis(2500)).await;

    let pid = Pid::from_raw(child.id() as i32);
    let _ = kill(pid, Signal::SIGKILL);
    let _ = child.wait();

    assert!(out.exists(), "arquivo deve existir após SIGKILL");
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("ffprobe");

    assert!(
        probe.status.success(),
        "ffprobe deve ler fMP4 do muxer após SIGKILL: {}",
        String::from_utf8_lossy(&probe.stderr)
    );
    // fMP4 após SIGKILL pode ter duration=N/A no ffprobe; o que importa é ter dados gravados
    let metadata = std::fs::metadata(&out).expect("metadata");
    assert!(
        metadata.len() > 10_000,
        "arquivo deve conter dados gravados: {} bytes",
        metadata.len()
    );
}
