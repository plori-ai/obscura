use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::{json, Value};

async fn probe(script: &str, fixture: &str) -> Value {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body></body>"));
    runtime.run_page_init();
    if !fixture.is_empty() {
        runtime.execute_script("audio-fixture", fixture).unwrap();
    }
    runtime.execute_script("audio-probe", &format!(r#"
        globalThis.result = null;
        (async () => {{ {script} }})().then(
            value => result = value,
            error => result = {{ name: error.name, message: error.message, stack: error.stack }}
        );
    "#)).unwrap();
    runtime.run_event_loop_bounded(5000).await.unwrap();
    runtime.evaluate("result").unwrap()
}

#[tokio::test]
async fn web_audio_renders_scheduled_notes_and_silence_at_the_requested_rate() {
    let fixture = include_str!("../../../render-repros/video-offline-audio.html");
    let fixture = fixture.split_once("<script>").unwrap().1.split_once("</script>").unwrap().0;
    let values = probe("return Promise.all([16000, 44100, 48000].map(renderNotes));", fixture).await;
    let expected = [0.0, 0.0, 0.5, -0.5, 0.0, 0.0, 0.25, -0.25, 0.0];
    let values = values.as_array().unwrap_or_else(|| panic!("{values}"));
    assert_eq!(values.len(), 3);
    for (value, rate) in values.iter().zip([16_000, 44_100, 48_000]) {
        assert_eq!(value["duration"], 1.0);
        assert_eq!(value["frames"], rate);
        assert_eq!(value["sampleRate"], rate);
        assert_eq!(value["channels"], 2);
        assert_eq!(value["silence"], true);
        for (sample, expected) in value["samples"].as_array().unwrap().iter().zip(expected) {
            assert!((sample.as_f64().unwrap() - expected).abs() < 0.0001, "{value}");
        }
    }
}

#[tokio::test]
async fn web_audio_suspends_more_than_once_and_validates_render_lifecycle() {
    let value = probe(r#"
        const cx = new OfflineAudioContext(1, 2048, 16000);
        const seen = [];
        const complete = new Promise(resolve => cx.oncomplete = resolve);
        const suspended = cx.suspend(512 / cx.sampleRate);
        const rendering = cx.startRendering();
        await suspended;
        seen.push(cx.state, cx.currentTime);
        const duplicate = cx.suspend(1024 / cx.sampleRate).then(() => null, e => e.name);
        const refused = await cx.suspend(1024 / cx.sampleRate).then(() => null, e => e.name);
        seen.push(refused);
        const tone = cx.createConstantSource();
        const capture = cx.createAnalyser();
        capture.fftSize = 32;
        tone.offset.value = -0.25;
        tone.connect(capture).connect(cx.destination);
        tone.start();
        await cx.resume();
        await duplicate;
        seen.push(cx.state, cx.currentTime);
        const resumed = cx.resume();
        const output = await rendering;
        await resumed;
        const event = await complete;
        const data = output.getChannelData(0);
        const tail = new Float32Array(32);
        capture.getFloatTimeDomainData(tail);
        const failure = await cx.startRendering().then(() => null, e => e.name);
        return [...seen, data[511], data[512], data[2047], tail[31],
            event.renderedBuffer === output, failure, cx.state, Object.keys(cx)];
    "#, "").await;
    assert_eq!(value, json!(["suspended", 0.032, "InvalidStateError", "suspended", 0.064, 0, -0.25, -0.25,
        -0.25, true, "InvalidStateError", "closed", []]));
}

#[tokio::test]
async fn web_audio_decodes_pcm_and_routes_it_through_a_filter_and_delay() {
    let value = probe(r#"
        const wav = new ArrayBuffer(52);
        const b = new DataView(wav);
        for (const [at, text] of [[0, 'RIFF'], [8, 'WAVEfmt '], [36, 'data']])
            for (let i = 0; i < text.length; i++) b.setUint8(at + i, text.charCodeAt(i));
        for (const [at, value] of [[4, 44], [16, 16], [24, 16000], [28, 32000], [40, 8]])
            b.setUint32(at, value, true);
        for (const [at, value] of [[20, 1], [22, 1], [32, 2], [34, 16], [44, 16384], [46, -8192]])
            b.setInt16(at, value, true);
        const cx = new OfflineAudioContext(2, 2048, 16000);
        const audio = await cx.decodeAudioData(wav);
        const samples = [...audio.getChannelData(0)];
        const source = cx.createBufferSource();
        source.buffer = audio;
        const filter = cx.createBiquadFilter();
        filter.type = "allpass";
        const delay = cx.createDelay();
        delay.delayTime.value = 128 / cx.sampleRate;
        const pan = cx.createStereoPanner();
        pan.pan.value = -1;
        source.connect(filter).connect(delay).connect(pan).connect(cx.destination);
        source.start(256 / cx.sampleRate);
        const output = await cx.startRendering();
        const left = output.getChannelData(0);
        const right = output.getChannelData(1);
        const bad = await cx.decodeAudioData(new ArrayBuffer(8)).then(() => null, e => e.name);
        return [wav.byteLength, samples, left.slice(0, 384).every(x => x === 0),
            Math.abs(left[384]) > 0.25, right.every(x => Math.abs(x) < 1e-7), bad];
    "#, "").await;
    assert_eq!(value, json!([0, [0.5, -0.25, 0, 0], true, true, true, "EncodingError"]));
}

#[tokio::test]
async fn web_audio_reuses_exposed_buffer_channels_across_render_passes() {
    let value = probe(r#"
        const buffer = new AudioBuffer({length: 4, sampleRate: 16000});
        const samples = buffer.getChannelData(0);
        samples[0] = 0.5;
        const first = new OfflineAudioContext(1, 512, 16000);
        const source = first.createBufferSource();
        source.buffer = buffer;
        source.connect(first.destination);
        source.start(128 / 16000);
        samples[0] = -0.25;
        const second = new OfflineAudioContext(1, 512, 16000);
        const other = second.createBufferSource();
        other.buffer = buffer;
        other.connect(second.destination);
        other.start(256 / 16000);
        const [a, b] = await Promise.all([first.startRendering(), second.startRendering()]);
        return [samples.length, samples === buffer.getChannelData(0),
            a.getChannelData(0)[128], b.getChannelData(0)[256]];
    "#, "").await;
    assert_eq!(value, json!([4, true, 0.5, -0.25]));
}
