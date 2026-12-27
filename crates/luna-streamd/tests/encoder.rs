use luna_streamd::encoder::{H264_PRIORITY, probe};

#[test]
fn probe_finds_something() {
    gstreamer::init().expect("gst init");
    let detected = probe();
    assert!(
        !detected.is_empty(),
        "probe() should find at least one encoder in this system"
    );
    assert!(
        H264_PRIORITY
            .iter()
            .any(|(name, _)| name == &detected[0].element)
    );

    // Os detectados respeitam a ordem de prioridade de H264_PRIORITY.
    let ranks: Vec<usize> = detected
        .iter()
        .map(|e| {
            H264_PRIORITY
                .iter()
                .position(|(name, _)| name == &e.element)
                .unwrap()
        })
        .collect();
    assert!(
        ranks.windows(2).all(|w| w[0] < w[1]),
        "probe() deve respeitar a ordem de prioridade: {:?}",
        detected
    );
}
