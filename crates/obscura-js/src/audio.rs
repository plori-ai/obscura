use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use deno_core::{op2, v8, GarbageCollected, OpDecl};
use deno_error::JsErrorBox;
use serde_json::{json, Value};
use web_audio_api::context::{BaseAudioContext, OfflineAudioContext};
use web_audio_api::node::*;
use web_audio_api::{AudioBuffer, AudioBufferOptions, AudioParam, AutomationRate, PeriodicWave, PeriodicWaveOptions, MAX_AUDIO_SAMPLES, MAX_CHANNELS};

type AudioResult<T> = Result<T, JsErrorBox>;

fn error(message: &'static str) -> JsErrorBox {
    JsErrorBox::generic(message)
}

fn panic_error(panic: Box<dyn std::any::Any + Send>) -> JsErrorBox {
    let message = panic.downcast_ref::<String>().map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("");
    let name = message.split_once(" - ").or_else(|| message.split_once(": "))
        .map(|(name, _)| name).unwrap_or("");
    match name {
        "TypeError" | "RangeError" | "IndexSizeError" | "InvalidAccessError"
        | "InvalidStateError" | "NotSupportedError" => JsErrorBox::generic(message.to_owned()),
        _ => error("OperationError - Audio processing failed"),
    }
}

fn checked<T>(f: impl FnOnce() -> AudioResult<T>) -> AudioResult<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(panic_error)?
}

fn check_buffer(channels: u32, length: u32, sample_rate: f32) -> AudioResult<()> {
    if !(1..=MAX_CHANNELS as u32).contains(&channels) || length == 0
        || !(3000.0..=768000.0).contains(&sample_rate)
        || u64::from(channels) * u64::from(length) > MAX_AUDIO_SAMPLES as u64
    {
        return Err(error("NotSupportedError - Unsupported audio buffer dimensions"));
    }
    Ok(())
}

struct Context {
    inner: Arc<OfflineAudioContext>,
    ended: Arc<Mutex<Vec<u32>>>,
}

struct Buffer(RefCell<AudioBuffer>);
struct Node(RefCell<NodeKind>);
struct Param(AudioParam);
struct Wave(PeriodicWave);

macro_rules! audio_handle {
    ($($ty:ident),+ $(,)?) => {
        $(
            // Audio handles own Rust values without references into the V8 heap.
            unsafe impl GarbageCollected for $ty {
                fn trace(&self, _: &mut v8::cppgc::Visitor) {}
                fn get_name(&self) -> &'static std::ffi::CStr { c"Audio" }
            }
        )+
    };
}

audio_handle!(Context, Buffer, Node, Param, Wave);

macro_rules! audio_nodes {
    ($( $kind:ident : $ty:ident = $create:expr ),+ $(,)?) => {
        enum NodeKind { $($kind($ty)),+ }

        impl NodeKind {
            fn create(context: &OfflineAudioContext, kind: &str, option: f64) -> AudioResult<Self> {
                Ok(match kind {
                    $(stringify!($kind) => Self::$kind(($create)(context, option))),+,
                    _ => return Err(error("NotSupportedError - Unsupported audio node")),
                })
            }

            fn as_node(&self) -> &dyn AudioNode {
                match self { $(Self::$kind(node) => node),+ }
            }
        }
    };
}

audio_nodes! {
    AudioDestinationNode: AudioDestinationNode = |cx: &OfflineAudioContext, _| cx.destination(),
    GainNode: GainNode = |cx: &OfflineAudioContext, _| cx.create_gain(),
    OscillatorNode: OscillatorNode = |cx: &OfflineAudioContext, _| cx.create_oscillator(),
    BiquadFilterNode: BiquadFilterNode = |cx: &OfflineAudioContext, _| cx.create_biquad_filter(),
    AudioBufferSourceNode: AudioBufferSourceNode = |cx: &OfflineAudioContext, _| cx.create_buffer_source(),
    StereoPannerNode: StereoPannerNode = |cx: &OfflineAudioContext, _| cx.create_stereo_panner(),
    DynamicsCompressorNode: DynamicsCompressorNode = |cx: &OfflineAudioContext, _| cx.create_dynamics_compressor(),
    DelayNode: DelayNode = |cx: &OfflineAudioContext, max| cx.create_delay(max),
    AnalyserNode: AnalyserNode = |cx: &OfflineAudioContext, _| cx.create_analyser(),
    ConvolverNode: ConvolverNode = |cx: &OfflineAudioContext, _| cx.create_convolver(),
    WaveShaperNode: WaveShaperNode = |cx: &OfflineAudioContext, _| cx.create_wave_shaper(),
    ChannelMergerNode: ChannelMergerNode = |cx: &OfflineAudioContext, inputs: f64| cx.create_channel_merger(inputs as usize),
    ChannelSplitterNode: ChannelSplitterNode = |cx: &OfflineAudioContext, outputs: f64| cx.create_channel_splitter(outputs as usize),
    ConstantSourceNode: ConstantSourceNode = |cx: &OfflineAudioContext, _| cx.create_constant_source(),
}

impl NodeKind {
    fn param(&self, name: &str) -> AudioResult<&AudioParam> {
        use NodeKind::*;
        Ok(match (self, name) {
            (GainNode(n), "gain") => n.gain(),
            (OscillatorNode(n), "frequency") => n.frequency(),
            (OscillatorNode(n), "detune") => n.detune(),
            (BiquadFilterNode(n), "frequency") => n.frequency(),
            (BiquadFilterNode(n), "detune") => n.detune(),
            (BiquadFilterNode(n), "gain") => n.gain(),
            (BiquadFilterNode(n), "Q") => n.q(),
            (AudioBufferSourceNode(n), "playbackRate") => n.playback_rate(),
            (AudioBufferSourceNode(n), "detune") => n.detune(),
            (StereoPannerNode(n), "pan") => n.pan(),
            (DynamicsCompressorNode(n), "threshold") => n.threshold(),
            (DynamicsCompressorNode(n), "knee") => n.knee(),
            (DynamicsCompressorNode(n), "ratio") => n.ratio(),
            (DynamicsCompressorNode(n), "attack") => n.attack(),
            (DynamicsCompressorNode(n), "release") => n.release(),
            (DelayNode(n), "delayTime") => n.delay_time(),
            (ConstantSourceNode(n), "offset") => n.offset(),
            _ => return Err(error("NotSupportedError - Unsupported audio parameter")),
        })
    }

    fn property(&mut self, name: &str, value: Option<Value>) -> AudioResult<Value> {
        macro_rules! property {
            ($get:expr, $set:expr, $convert:expr) => {{
                if let Some(value) = value {
                    ($set)(($convert)(&value)?);
                    return Ok(Value::Null);
                }
                json!($get)
            }};
        }
        let number = |v: &Value| v.as_f64().ok_or_else(|| error("TypeError - Expected a number"));
        let int = |v: &Value| v.as_u64().map(|v| v as usize).ok_or_else(|| error("TypeError - Expected an integer"));
        let boolean = |v: &Value| v.as_bool().ok_or_else(|| error("TypeError - Expected a boolean"));
        let enumeration = |v: &Value| {
            v.as_u64().map(|v| v as u32).ok_or_else(|| error("TypeError - Invalid enumeration value"))
        };
        let node = self.as_node();
        use NodeKind::*;
        Ok(match name {
            "numberOfInputs" => json!(node.number_of_inputs()),
            "numberOfOutputs" => json!(node.number_of_outputs()),
            "channelCount" => property!(node.channel_count(), |v| node.set_channel_count(v), int),
            "channelCountMode" => property!(node.channel_count_mode() as u32,
                |v: u32| node.set_channel_count_mode(v.into()), enumeration),
            "channelInterpretation" => property!(node.channel_interpretation() as u32,
                |v: u32| node.set_channel_interpretation(v.into()), enumeration),
            _ => match (self, name) {
                (AudioDestinationNode(n), "maxChannelCount") => json!(n.max_channel_count()),
                (OscillatorNode(n), "type") => property!(n.type_() as u32, |v: u32| n.set_type(v.into()), enumeration),
                (BiquadFilterNode(n), "type") => property!(n.type_() as u32, |v: u32| n.set_type(v.into()), enumeration),
                (AudioBufferSourceNode(n), "loop") => property!(n.loop_(), |v| n.set_loop(v), boolean),
                (AudioBufferSourceNode(n), "loopStart") => property!(n.loop_start(), |v| n.set_loop_start(v), number),
                (AudioBufferSourceNode(n), "loopEnd") => property!(n.loop_end(), |v| n.set_loop_end(v), number),
                (DynamicsCompressorNode(n), "reduction") => json!(n.reduction()),
                (AnalyserNode(n), "fftSize") => property!(n.fft_size(), |v| n.set_fft_size(v), int),
                (AnalyserNode(n), "frequencyBinCount") => json!(n.frequency_bin_count()),
                (AnalyserNode(n), "minDecibels") => property!(n.min_decibels(), |v| n.set_min_decibels(v), number),
                (AnalyserNode(n), "maxDecibels") => property!(n.max_decibels(), |v| n.set_max_decibels(v), number),
                (AnalyserNode(n), "smoothingTimeConstant") => property!(n.smoothing_time_constant(),
                    |v| n.set_smoothing_time_constant(v), number),
                (ConvolverNode(n), "normalize") => property!(n.normalize(), |v| n.set_normalize(v), boolean),
                (WaveShaperNode(n), "oversample") => property!(n.oversample() as u32,
                    |v: u32| n.set_oversample(v.into()), enumeration),
                _ => return Err(error("NotSupportedError - Unsupported audio node property")),
            },
        })
    }
}

#[op2]
#[cppgc]
fn op_audio_context(channels: u32, length: u32, sample_rate: f32) -> Result<Context, JsErrorBox> {
    checked(|| {
        check_buffer(channels, length, sample_rate)?;
        Ok(Context {
            inner: Arc::new(OfflineAudioContext::new(channels as usize, length as usize, sample_rate)),
            ended: Arc::default(),
        })
    })
}

#[op2(fast)]
fn op_audio_time(#[cppgc] context: &Context) -> f64 {
    context.inner.current_time()
}

#[op2]
#[serde]
fn op_audio_ended(#[cppgc] context: &Context) -> Vec<u32> {
    std::mem::take(&mut *context.ended.lock().unwrap_or_else(|error| error.into_inner()))
}

#[op2]
#[cppgc]
fn op_audio_node(#[cppgc] context: &Context, #[string] kind: &str, option: f64) -> Result<Node, JsErrorBox> {
    checked(|| Ok(Node(RefCell::new(NodeKind::create(&context.inner, kind, option)?))))
}

#[op2]
#[cppgc]
fn op_audio_node_param(#[cppgc] node: &Node, #[string] property: &str) -> Result<Param, JsErrorBox> {
    checked(|| Ok(Param(node.0.borrow().param(property)?.clone())))
}

#[op2]
#[serde]
fn op_audio_node_property(#[cppgc] node: &Node, #[string] property: &str, #[serde] value: Option<serde_json::Value>) -> Result<serde_json::Value, JsErrorBox> {
    checked(|| node.0.borrow_mut().property(property, value))
}

#[op2]
fn op_audio_connect(
    #[cppgc] source: &Node,
    #[cppgc] target: Option<&Node>,
    #[cppgc] param: Option<&Param>,
    output: Option<u32>,
    input: Option<u32>,
    connect: bool,
) -> Result<(), JsErrorBox> {
    checked(|| {
        let source = source.0.borrow();
        let node = target.map(|target| target.0.borrow());
        let target = node.as_ref().map(|node| node.as_node())
            .or_else(|| param.map(|param| &param.0 as &dyn AudioNode));
        let source = source.as_node();
        let output = output.map(|port| port as usize);
        let input = input.map(|port| port as usize);
        match (connect, target, output, input) {
            (true, Some(target), output, input) => {
                source.connect_from_output_to_input(target, output.unwrap_or(0), input.unwrap_or(0));
            }
            (false, None, None, _) => source.disconnect(),
            (false, None, Some(output), _) => source.disconnect_output(output),
            (false, Some(target), None, _) => source.disconnect_dest(target),
            (false, Some(target), Some(output), None) => source.disconnect_dest_from_output(target, output),
            (false, Some(target), Some(output), Some(input)) => source.disconnect_dest_from_output_to_input(target, output, input),
            _ => return Err(error("TypeError - Expected an audio destination")),
        }
        Ok(())
    })
}

#[op2]
fn op_audio_schedule_source(
    #[cppgc] context: &Context, #[cppgc] node: &Node, when: f64, offset: f64,
    duration: Option<f64>, source_id: Option<u32>,
) -> Result<(), JsErrorBox> {
    checked(|| {
        let mut node = node.0.borrow_mut();
        if let Some(id) = source_id {
            let ended = Arc::clone(&context.ended);
            let onended = move |_| {
                ended.lock().unwrap_or_else(|error| error.into_inner()).push(id);
            };
            match &mut *node {
                NodeKind::OscillatorNode(n) => { n.start_at(when); n.set_onended(onended); }
                NodeKind::ConstantSourceNode(n) => { n.start_at(when); n.set_onended(onended); }
                NodeKind::AudioBufferSourceNode(n) => {
                    if let Some(duration) = duration {
                        n.start_at_with_offset_and_duration(when, offset, duration);
                    } else {
                        n.start_at_with_offset(when, offset);
                    }
                    n.set_onended(onended);
                }
                _ => return Err(error("TypeError - Expected an audio source")),
            }
        } else {
            match &mut *node {
                NodeKind::OscillatorNode(n) => n.stop_at(when),
                NodeKind::ConstantSourceNode(n) => n.stop_at(when),
                NodeKind::AudioBufferSourceNode(n) => n.stop_at(when),
                _ => return Err(error("TypeError - Expected an audio source")),
            }
        }
        Ok(())
    })
}

#[op2]
#[serde]
fn op_audio_param(#[cppgc] param: &Param, #[string] action: &str, a: f64, b: f64, c: f64) -> Result<serde_json::Value, JsErrorBox> {
    checked(|| {
        let p = &param.0;
        match action {
            "value" => return Ok(json!(p.value())),
            "defaultValue" => return Ok(json!(p.default_value())),
            "minValue" => return Ok(json!(p.min_value())),
            "maxValue" => return Ok(json!(p.max_value())),
            "automationRate" => return Ok(json!(if p.automation_rate() == AutomationRate::A { "a-rate" } else { "k-rate" })),
            "rate" => p.set_automation_rate(if a == 0.0 { AutomationRate::A } else { AutomationRate::K }),
            "set" => { p.set_value(a as f32); }
            "setValueAtTime" => { p.set_value_at_time(a as f32, b); }
            "linearRampToValueAtTime" => { p.linear_ramp_to_value_at_time(a as f32, b); }
            "exponentialRampToValueAtTime" => { p.exponential_ramp_to_value_at_time(a as f32, b); }
            "setTargetAtTime" => { p.set_target_at_time(a as f32, b, c); }
            "cancelScheduledValues" => { p.cancel_scheduled_values(a); }
            "cancelAndHoldAtTime" => { p.cancel_and_hold_at_time(a); }
            _ => return Err(error("NotSupportedError - Unsupported audio automation")),
        }
        Ok(Value::Null)
    })
}

#[op2(fast)]
fn op_audio_param_curve(#[cppgc] param: &Param, #[buffer] values: &[u8], start: f64, duration: f64) -> Result<(), JsErrorBox> {
    checked(|| {
        param.0.set_value_curve_at_time(float_slice(values)?, start, duration);
        Ok(())
    })
}

fn float_slice(bytes: &[u8]) -> AudioResult<&[f32]> {
    bytemuck::try_cast_slice(bytes).map_err(|_| error("TypeError - Expected a Float32Array"))
}

fn float_slice_mut(bytes: &mut [u8]) -> AudioResult<&mut [f32]> {
    bytemuck::try_cast_slice_mut(bytes).map_err(|_| error("TypeError - Expected a Float32Array"))
}

#[op2]
#[cppgc]
fn op_audio_buffer(channels: u32, length: u32, sample_rate: f32) -> Result<Buffer, JsErrorBox> {
    checked(|| {
        check_buffer(channels, length, sample_rate)?;
        Ok(Buffer(RefCell::new(AudioBuffer::new(AudioBufferOptions {
            number_of_channels: channels as usize, length: length as usize, sample_rate,
        }))))
    })
}

#[op2]
#[serde]
fn op_audio_buffer_info(#[cppgc] buffer: &Buffer) -> (usize, usize, f32) {
    let buffer = buffer.0.borrow();
    (buffer.number_of_channels(), buffer.length(), buffer.sample_rate())
}

#[op2]
#[buffer]
fn op_audio_buffer_read(#[cppgc] buffer: &Buffer, channel: u32) -> Result<Vec<u8>, JsErrorBox> {
    checked(|| {
        let buffer = buffer.0.borrow();
        Ok(bytemuck::cast_slice(buffer.get_channel_data(channel as usize)).to_vec())
    })
}

#[op2(fast)]
fn op_audio_buffer_write(#[cppgc] buffer: &Buffer, channel: u32, #[buffer] values: &[u8]) -> Result<(), JsErrorBox> {
    checked(|| {
        let mut buffer = buffer.0.borrow_mut();
        let existing: &[u8] = bytemuck::cast_slice(buffer.get_channel_data(channel as usize));
        if existing.len() != values.len() {
            return Err(error("IndexSizeError - Audio channel length differs"));
        }
        if existing != values {
            buffer.get_channel_data_mut(channel as usize).copy_from_slice(float_slice(values)?);
        }
        Ok(())
    })
}

#[op2(fast)]
fn op_audio_node_buffer(#[cppgc] node: &Node, #[cppgc] buffer: Option<&Buffer>) -> Result<(), JsErrorBox> {
    checked(|| {
        let buffer = buffer.map(|buffer| buffer.0.borrow().clone());
        match (&mut *node.0.borrow_mut(), buffer) {
            (NodeKind::AudioBufferSourceNode(n), Some(buffer)) => n.set_buffer(buffer),
            (NodeKind::AudioBufferSourceNode(n), None) => n.clear_buffer(),
            (NodeKind::ConvolverNode(n), Some(buffer)) => n.set_buffer(buffer),
            (NodeKind::ConvolverNode(n), None) => n.clear_buffer(),
            _ => return Err(error("TypeError - Expected an audio buffer node")),
        }
        Ok(())
    })
}

#[op2(fast)]
fn op_audio_analyse(#[cppgc] node: &Node, #[string] method: &str, #[buffer] output: &mut [u8]) -> Result<(), JsErrorBox> {
    checked(|| {
        let NodeKind::AnalyserNode(n) = &mut *node.0.borrow_mut() else {
            return Err(error("TypeError - Expected an analyser node"));
        };
        match method {
            "getByteTimeDomainData" => n.get_byte_time_domain_data(output),
            "getByteFrequencyData" => n.get_byte_frequency_data(output),
            "getFloatTimeDomainData" => n.get_float_time_domain_data(float_slice_mut(output)?),
            "getFloatFrequencyData" => n.get_float_frequency_data(float_slice_mut(output)?),
            _ => return Err(error("NotSupportedError - Unsupported audio analysis")),
        }
        Ok(())
    })
}

#[op2]
#[buffer]
fn op_audio_frequency_response(
    #[cppgc] node: &Node, #[buffer] frequencies: &[u8],
) -> Result<Vec<u8>, JsErrorBox> {
    checked(|| {
        let NodeKind::BiquadFilterNode(n) = &*node.0.borrow() else {
            return Err(error("TypeError - Expected a biquad filter"));
        };
        let frequencies = float_slice(frequencies)?;
        let mut response = vec![0.0; frequencies.len() * 2];
        let (magnitudes, phases) = response.split_at_mut(frequencies.len());
        n.get_frequency_response(frequencies, magnitudes, phases);
        Ok(bytemuck::cast_slice(&response).to_vec())
    })
}

#[op2]
fn op_audio_shape(#[cppgc] node: &Node, #[buffer] curve: Option<&[u8]>) -> Result<(), JsErrorBox> {
    checked(|| {
        let NodeKind::WaveShaperNode(n) = &mut *node.0.borrow_mut() else {
            return Err(error("TypeError - Expected a waveshaper node"));
        };
        if let Some(curve) = curve {
            n.set_curve(float_slice(curve)?.to_vec());
        } else {
            n.clear_curve();
        }
        Ok(())
    })
}

#[op2]
#[cppgc]
fn op_audio_wave(
    #[cppgc] context: &Context, #[buffer] real: &[u8], #[buffer] imaginary: &[u8], disable_normalization: bool,
) -> Result<Wave, JsErrorBox> {
    checked(|| Ok(Wave(PeriodicWave::new(&*context.inner, PeriodicWaveOptions {
        real: Some(float_slice(real)?.to_vec()), imag: Some(float_slice(imaginary)?.to_vec()), disable_normalization,
    }))))
}

#[op2(fast)]
fn op_audio_oscillator_wave(#[cppgc] node: &Node, #[cppgc] wave: &Wave) -> Result<(), JsErrorBox> {
    checked(|| {
        let NodeKind::OscillatorNode(n) = &mut *node.0.borrow_mut() else {
            return Err(error("TypeError - Expected an oscillator"));
        };
        n.set_periodic_wave(wave.0.clone());
        Ok(())
    })
}

struct CancelRender(Option<tokio::sync::oneshot::Sender<()>>);

impl Drop for CancelRender {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            let _ = cancel.send(());
        }
    }
}

#[op2]
#[cppgc]
async fn op_audio_render(#[cppgc] context: &Context) -> Result<Buffer, JsErrorBox> {
    let context = Arc::clone(&context.inner);
    let handle = tokio::runtime::Handle::current();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let _cancel = CancelRender(Some(sender));
    let buffer = tokio::task::spawn_blocking(move || {
        checked(|| handle.block_on(async move {
            tokio::select! {
                result = context.start_rendering() => Ok(result),
                _ = receiver => Err(error("AbortError - Audio rendering was cancelled")),
            }
        }))
    }).await.map_err(|_| error("OperationError - Audio rendering failed"))??;
    Ok(Buffer(RefCell::new(buffer)))
}

#[op2]
async fn op_audio_suspend(#[cppgc] context: &Context, at: f64) -> Result<(), JsErrorBox> {
    context.inner.try_suspend(at).await.map_err(|message| JsErrorBox::generic(message.to_owned()))
}

#[op2]
async fn op_audio_resume(#[cppgc] context: &Context) -> Result<(), JsErrorBox> {
    context.inner.try_resume().await.map_err(|message| JsErrorBox::generic(message.to_owned()))
}

#[op2]
#[cppgc]
async fn op_audio_decode(#[buffer(copy)] bytes: Vec<u8>, rate: f32) -> Result<Buffer, JsErrorBox> {
    let buffer = tokio::task::spawn_blocking(move || checked(|| {
        let context = OfflineAudioContext::new(1, 1, rate);
        context.decode_audio_data_sync(std::io::Cursor::new(bytes))
            .map_err(|_| error("EncodingError - Unable to decode audio data"))
    })).await.map_err(|_| error("EncodingError - Unable to decode audio data"))??;
    Ok(Buffer(RefCell::new(buffer)))
}

#[cfg(feature = "render")]
fn audio_buffer_reader_key<'s>(scope: &mut v8::PinScope<'s, '_>) -> v8::Local<'s, v8::Private> {
    let name = v8::String::new(scope, "AudioBuffer#snapshot").unwrap();
    v8::Private::for_api(scope, Some(name))
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_audio_buffer_reader<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    buffer: v8::Local<'s, v8::Object>,
    reader: v8::Local<'s, v8::Function>,
) {
    let key = audio_buffer_reader_key(scope);
    buffer.set_private(scope, key, reader.into());
}

#[cfg(feature = "render")]
pub struct VideoAudio(AudioBuffer);

#[cfg(feature = "render")]
impl VideoAudio {
    pub(crate) fn from_v8<'s>(
        scope: &mut v8::PinScope<'s, '_>,
        value: v8::Local<'s, v8::Value>,
    ) -> Result<Self, String> {
        let wrong_type = "must be an AudioBuffer or a promise of one";
        let buffer = v8::Local::<v8::Object>::try_from(value).map_err(|_| wrong_type)?;
        let key = audio_buffer_reader_key(scope);
        let reader = buffer.get_private(scope, key)
            .and_then(|value| v8::Local::<v8::Function>::try_from(value).ok())
            .ok_or(wrong_type)?;
        let snapshot = reader.call(scope, buffer.into(), &[]).ok_or("could not read audio samples")?;
        let snapshot = deno_core::cppgc::try_unwrap_cppgc_object::<Buffer>(scope, snapshot)
            .ok_or("could not read audio samples")?;
        let mut audio = snapshot.0.borrow().clone();
        let whole_rate = audio.sample_rate().round();
        if whole_rate != audio.sample_rate() {
            audio.resample(whole_rate);
        }
        Ok(Self(audio))
    }

    pub fn sample_rate(&self) -> u32 {
        self.0.sample_rate() as u32
    }

    pub fn number_of_channels(&self) -> usize {
        self.0.number_of_channels()
    }

    pub fn write_pcm_f32le(&self, output: &mut impl std::io::Write) -> std::io::Result<()> {
        const FRAMES: usize = 4096;
        let channels: Vec<_> = (0..self.number_of_channels())
            .map(|index| self.0.get_channel_data(index))
            .collect();
        let mut bytes = Vec::with_capacity(FRAMES * channels.len() * size_of::<f32>());
        for first in (0..self.0.length()).step_by(FRAMES) {
            bytes.clear();
            for frame in first..(first + FRAMES).min(self.0.length()) {
                for channel in &channels {
                    bytes.extend_from_slice(&channel[frame].to_le_bytes());
                }
            }
            output.write_all(&bytes)?;
        }
        Ok(())
    }
}

pub(crate) fn ops() -> Vec<OpDecl> {
    vec![
        op_audio_context(), op_audio_time(), op_audio_ended(),
        op_audio_node(), op_audio_node_param(), op_audio_node_property(), op_audio_connect(),
        op_audio_schedule_source(), op_audio_param(), op_audio_param_curve(),
        op_audio_buffer(), op_audio_buffer_info(), op_audio_buffer_read(), op_audio_buffer_write(),
        op_audio_node_buffer(), op_audio_analyse(), op_audio_frequency_response(), op_audio_shape(),
        op_audio_wave(), op_audio_oscillator_wave(), op_audio_render(), op_audio_suspend(),
        op_audio_resume(), op_audio_decode(),
        #[cfg(feature = "render")]
        op_audio_buffer_reader(),
    ]
}
