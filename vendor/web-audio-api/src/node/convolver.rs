use std::any::Any;

use fft_convolver::{FFTConvolver, FFTConvolverError};

use crate::buffer::AudioBuffer;
use crate::context::{AudioContextRegistration, BaseAudioContext};
use crate::render::{
    AudioParamValues, AudioProcessor, AudioRenderQuantum, AudioWorkletGlobalScope,
};
use crate::RENDER_QUANTUM_SIZE;

use super::{AudioNode, AudioNodeOptions, ChannelConfig, ChannelCountMode, ChannelInterpretation};

/// Scale buffer by an equal-power normalization
// see - <https://webaudio.github.io/web-audio-api/#dom-convolvernode-normalize>
fn normalize_buffer(buffer: &AudioBuffer) -> f32 {
    let gain_calibration = 0.00125;
    let gain_calibration_sample_rate = 44100.;
    let min_power = 0.000125;

    // Normalize by RMS power.
    let number_of_channels = buffer.number_of_channels();
    let length = buffer.length();
    let sample_rate = buffer.sample_rate();

    let mut power: f32 = buffer
        .channels()
        .iter()
        .map(|c| c.as_slice().iter().map(|&s| s * s).sum::<f32>())
        .sum();

    power = (power / (number_of_channels * length) as f32).sqrt();

    // Protect against accidental overload.
    if !power.is_finite() || power.is_nan() || power < min_power {
        power = min_power;
    }

    let mut scale = 1. / power;

    // Calibrate to make perceived volume same as unprocessed.
    scale *= gain_calibration;

    // Scale depends on sample-rate.
    scale *= gain_calibration_sample_rate / sample_rate;

    // True-stereo compensation.
    if number_of_channels == 4 {
        scale *= 0.5;
    }

    scale
}

/// Block size of the head partition: one render quantum, so the head adds no latency.
const HEAD_BLOCK_SIZE: usize = RENDER_QUANTUM_SIZE;

/// Each tail stage uses a block size this many times larger than the previous one.
///
/// Chosen by measurement for impulse responses of 0.9 s and 1.9 s at 48 kHz, called once per
/// render quantum. After a 128-sample head, these were compared: one tail stage with a block
/// from 1024 to 16384; growth 2 (256, 512, ..., 8192 or 32768); growth 4 (512, 2048, 8192 or
/// 32768, and 256, 1024, 4096, 16384); growth 8 (1024, 8192 and 1024, 8192, 65536); and
/// mixed layouts such as 512, 4096. Growth 8 with the stage rule below had the lowest median
/// CPU time at both lengths. The best growth 4 layout (512, 2048, 8192) was 3 and 6 percent
/// slower, within the run-to-run spread; other growth 4 layouts were 11 to 21 percent
/// slower, growth 2 was 1.4 to 1.95 times slower and the best single tail stage 1.3 to 1.5
/// times slower.
const STAGE_GROWTH: usize = 8;

/// Zero-latency convolution with non-uniform partitions, every stage computed in the
/// calling thread.
///
/// A single uniformly partitioned convolver needs a small block to add no latency, and then
/// pays one forward and one inverse FFT per block plus one complex multiply-accumulate per
/// partition of the whole impulse response. Here only the start of the impulse response is
/// convolved at the small head block size; later parts of it use larger blocks, which cost
/// fewer FFTs and partitions per sample.
///
/// Layout, for an impulse response `h` of length `L` and stage blocks `B1 < B2 < ...`
/// (`B1 = HEAD_BLOCK_SIZE * STAGE_GROWTH`, each next block `STAGE_GROWTH` times larger):
///
/// - the head convolves `h[0..B1)` with block `HEAD_BLOCK_SIZE`;
/// - stage `i` convolves `h[Bi..B(i+1))` (the last stage up to `L`) with block `Bi`.
///
/// A stage with block `B` exists only when `L >= 2 * B`, so that it holds at least one full
/// partition. Measured at `L = k * B` for `B` = 1024, 8192 and 65536, adding the stage was
/// faster from about `k = 2` on.
///
/// Why a stage that starts at offset `B` needs no extra delay: when input block `b` of a
/// stage is complete, the stage's uniform convolver returns `y[bB..(b+1)B)` with
/// `y = x * h[B..)`. That part of `y` belongs at output times `(b+1)B..(b+2)B`, which is the
/// next block, so the stage plays the block it just computed during the next block.
///
/// This follows the two-stage design of HiFi-LoFi's `TwoStageFFTConvolver` (MIT,
/// <https://github.com/HiFi-LoFi/FFTConvolver>), extended to more stages as in W. G. Gardner,
/// "Efficient Convolution without Input-Output Delay", J. Audio Eng. Soc. 43(3), 127-136,
/// 1995. HiFi-LoFi computes its tail on a background thread during the following block, so
/// its tail result is one block late: the tail starts at offset `2B` and an extra stage at
/// the head block size covers `h[B..2B)`. Here every stage is computed synchronously at its
/// block boundary, so a stage can start at `B` and that extra stage is not needed.
struct StagedConvolver {
    head: FFTConvolver<f32>,
    stages: Vec<ConvolverStage>,
    /// Samples processed, modulo the largest stage block size
    position: usize,
}

struct ConvolverStage {
    block_size: usize,
    convolver: FFTConvolver<f32>,
    /// Input of the current block
    input: Vec<f32>,
    /// Output computed from the previous block, played during the current block
    output: Vec<f32>,
}

impl StagedConvolver {
    fn new(impulse_response: &[f32]) -> Result<Self, FFTConvolverError> {
        let length = impulse_response.len();

        // stage block sizes, all powers of two (`HEAD_BLOCK_SIZE` is one), so every stage
        // boundary is also a boundary of every smaller stage
        let mut blocks = Vec::new();
        let mut block_size = HEAD_BLOCK_SIZE * STAGE_GROWTH;
        while length >= 2 * block_size {
            blocks.push(block_size);
            block_size *= STAGE_GROWTH;
        }

        let head_length = blocks.first().map_or(length, |&b| b);
        let mut head = FFTConvolver::default();
        head.init(HEAD_BLOCK_SIZE, &impulse_response[..head_length])?;

        let mut stages = Vec::with_capacity(blocks.len());
        for (i, &block_size) in blocks.iter().enumerate() {
            let end = blocks.get(i + 1).map_or(length, |&b| b);
            let mut convolver = FFTConvolver::default();
            convolver.init(block_size, &impulse_response[block_size..end])?;
            stages.push(ConvolverStage {
                block_size,
                convolver,
                input: vec![0.; block_size],
                output: vec![0.; block_size],
            });
        }

        Ok(Self {
            head,
            stages,
            position: 0,
        })
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<(), FFTConvolverError> {
        self.head.process(input, output)?;

        let (smallest, largest) = match (self.stages.first(), self.stages.last()) {
            (Some(first), Some(last)) => (first.block_size, last.block_size),
            _ => return Ok(()),
        };

        let mut processed = 0;
        while processed < input.len() {
            // advance at most to the next block boundary of the smallest stage
            let count = (smallest - self.position % smallest).min(input.len() - processed);
            let range = processed..processed + count;

            for stage in &mut self.stages {
                let offset = self.position % stage.block_size;
                let current = offset..offset + count;

                output[range.clone()]
                    .iter_mut()
                    .zip(&stage.output[current.clone()])
                    .for_each(|(o, s)| *o += *s);
                stage.input[current].copy_from_slice(&input[range.clone()]);

                if offset + count == stage.block_size {
                    // one call with exactly one block: one FFT pair and the stage's
                    // partition products, output aligned with the block
                    stage.convolver.process(&stage.input, &mut stage.output)?;
                }
            }

            self.position = (self.position + count) % largest;
            processed += count;
        }

        Ok(())
    }
}

/// `ConvolverNode` options
//dictionary ConvolverOptions : AudioNodeOptions {
//  AudioBuffer? buffer;
//  boolean disableNormalization = false;
//};
#[derive(Clone, Debug)]
pub struct ConvolverOptions {
    /// The desired buffer for the ConvolverNode
    pub buffer: Option<AudioBuffer>,
    /// The opposite of the desired initial value for the normalize attribute
    pub disable_normalization: bool,
    /// AudioNode options
    pub audio_node_options: AudioNodeOptions,
}

impl Default for ConvolverOptions {
    fn default() -> Self {
        Self {
            buffer: None,
            disable_normalization: false,
            audio_node_options: AudioNodeOptions {
                channel_count: 2,
                channel_count_mode: ChannelCountMode::ClampedMax,
                channel_interpretation: ChannelInterpretation::Speakers,
            },
        }
    }
}

/// Assert that the channel count is valid for the ConvolverNode
/// see <https://webaudio.github.io/web-audio-api/#audionode-channelcount-constraints>
///
/// # Panics
///
/// This function panics if given count is greater than 2
///
#[track_caller]
#[inline(always)]
fn assert_valid_channel_count(count: usize) {
    assert!(
        count <= 2,
        "NotSupportedError - ConvolverNode channel count cannot be greater than two"
    );
}

/// Assert that the channel count mode is valid for the ConvolverNode
/// see <https://webaudio.github.io/web-audio-api/#audionode-channelcountmode-constraints>
///
/// # Panics
///
/// This function panics if given count mode is [`ChannelCountMode::Max`]
///
#[track_caller]
#[inline(always)]
fn assert_valid_channel_count_mode(mode: ChannelCountMode) {
    assert_ne!(
        mode,
        ChannelCountMode::Max,
        "NotSupportedError - ConvolverNode channel count mode cannot be set to max"
    );
}

/// Processing node which applies a linear convolution effect given an impulse response.
///
/// - MDN documentation: <https://developer.mozilla.org/en-US/docs/Web/API/ConvolverNode>
/// - specification: <https://webaudio.github.io/web-audio-api/#ConvolverNode>
/// - see also: [`BaseAudioContext::create_convolver`]
///
/// The current implementation only handles mono-to-mono convolutions. The provided impulse
/// response buffer and the input signal will be downmixed appropriately.
///
/// # Usage
///
/// ```no_run
/// use std::fs::File;
///
/// use web_audio_api::context::{AudioContext, BaseAudioContext};
/// use web_audio_api::node::{AudioNode, AudioScheduledSourceNode, ConvolverNode, ConvolverOptions};
///
/// let context = AudioContext::default();
/// let file = File::open("samples/vocals-dry.wav").unwrap();
/// let audio_buffer = context.decode_audio_data_sync(file).unwrap();
///
/// let impulse_file = File::open("samples/small-room-response.wav").unwrap();
/// let impulse_buffer = context.decode_audio_data_sync(impulse_file).unwrap();
///
/// let mut src = context.create_buffer_source();
/// src.set_buffer(audio_buffer);
///
/// let mut convolve = ConvolverNode::new(&context, ConvolverOptions::default());
/// convolve.set_buffer(impulse_buffer);
///
/// src.connect(&convolve);
/// convolve.connect(&context.destination());
/// src.start();
/// std::thread::sleep(std::time::Duration::from_millis(4_000));
/// ```
///
/// # Examples
///
/// - `cargo run --release --example convolution`
///
#[derive(Debug)]
pub struct ConvolverNode {
    /// Represents the node instance and its associated audio context
    registration: AudioContextRegistration,
    /// Info about audio node channel configuration
    channel_config: ChannelConfig,
    /// Perform equal power normalization on response buffer
    normalize: bool,
    /// The response buffer, nullable
    buffer: Option<AudioBuffer>,
}

impl AudioNode for ConvolverNode {
    fn registration(&self) -> &AudioContextRegistration {
        &self.registration
    }

    fn channel_config(&self) -> &ChannelConfig {
        &self.channel_config
    }

    fn number_of_inputs(&self) -> usize {
        1
    }

    fn number_of_outputs(&self) -> usize {
        1
    }

    // see <https://webaudio.github.io/web-audio-api/#audionode-channelcount-constraints>
    fn set_channel_count(&self, count: usize) {
        assert_valid_channel_count(count);
        self.channel_config.set_count(count, self.registration());
    }

    // see <https://webaudio.github.io/web-audio-api/#audionode-channelcountmode-constraints>
    fn set_channel_count_mode(&self, mode: ChannelCountMode) {
        assert_valid_channel_count_mode(mode);
        self.channel_config
            .set_count_mode(mode, self.registration());
    }
}

impl ConvolverNode {
    /// returns a `ConvolverNode` instance
    ///
    /// # Arguments
    ///
    /// * `context` - audio context in which the audio node will live.
    /// * `options` - convolver options
    ///
    /// # Panics
    ///
    /// Panics when an AudioBuffer is provided via the `ConvolverOptions` with a sample rate
    /// different from the audio context sample rate.
    pub fn new<C: BaseAudioContext>(context: &C, options: ConvolverOptions) -> Self {
        let ConvolverOptions {
            buffer,
            disable_normalization,
            audio_node_options,
        } = options;

        assert_valid_channel_count(audio_node_options.channel_count);
        assert_valid_channel_count_mode(audio_node_options.channel_count_mode);

        let mut node = context.base().register(move |registration| {
            let renderer = ConvolverRenderer {
                convolvers: None,
                impulse_length: 0,
                impulse_number_of_channels: 0,
                tail_count: 0,
            };

            let node = Self {
                registration,
                channel_config: audio_node_options.into(),
                normalize: !disable_normalization,
                buffer: None,
            };

            (node, Box::new(renderer))
        });

        // renderer has been sent to render thread, we can send it messages
        if let Some(buffer) = buffer {
            node.set_buffer(buffer);
        }

        node
    }

    /// Get the current impulse response buffer
    pub fn buffer(&self) -> Option<&AudioBuffer> {
        self.buffer.as_ref()
    }

    /// Set or update the impulse response buffer
    ///
    /// # Panics
    ///
    /// Panics when the sample rate of the provided AudioBuffer differs from the audio context
    /// sample rate.
    pub fn set_buffer(&mut self, buffer: AudioBuffer) {
        // If the buffer number of channels is not 1, 2, 4, or if the sample-rate of the buffer is
        // not the same as the sample-rate of its associated BaseAudioContext, a NotSupportedError
        // MUST be thrown.

        let sample_rate = buffer.sample_rate();
        assert_eq!(
            sample_rate,
            self.context().sample_rate(),
            "NotSupportedError - sample rate of the convolution buffer must match the audio context"
        );

        let number_of_channels = buffer.number_of_channels();
        assert!(
            [1, 2, 4].contains(&number_of_channels),
            "NotSupportedError - the convolution buffer must consist of 1, 2 or 4 channels"
        );

        // normalize before padding because the length of the buffer affects the scale
        let scale = if self.normalize {
            normalize_buffer(&buffer)
        } else {
            1.
        };

        let mut convolvers = Vec::<StagedConvolver>::new();

        // Handle multichannel IR
        // cf. https://webaudio.github.io/web-audio-api/#Convolution-channel-configurations
        // Note that in case of mono IR we create 2 convolvers to properly handle stereo input
        for index in 0..number_of_channels.max(2) {
            // make sure we don't try to access an inexisting channel, cf. note above
            let channel = index.min(number_of_channels - 1);

            let mut scaled_channel = vec![0.; buffer.length()];
            scaled_channel
                .iter_mut()
                .zip(buffer.get_channel_data(channel))
                .for_each(|(o, i)| *o = *i * scale);

            let convolver = StagedConvolver::new(&scaled_channel)
                .expect("Unable to initialize convolution engine");

            convolvers.push(convolver);
        }

        let msg = ConvolverInfosMessage {
            convolvers: Some(convolvers),
            impulse_length: buffer.length(),
            impulse_number_of_channels: number_of_channels,
        };

        self.registration.post_message(msg);
        self.buffer = Some(buffer);
    }

    /// Clear the impulse response and discard any pending convolution tail.
    /// Without an impulse response, the node outputs silence.
    pub fn clear_buffer(&mut self) {
        self.buffer = None;
        self.registration.post_message(ConvolverInfosMessage {
            convolvers: None,
            impulse_length: 0,
            impulse_number_of_channels: 0,
        });
    }

    /// Denotes if the response buffer will be scaled with an equal-power normalization
    pub fn normalize(&self) -> bool {
        self.normalize
    }

    /// Update the `normalize` setting. This will only have an effect when `set_buffer` is called.
    pub fn set_normalize(&mut self, value: bool) {
        self.normalize = value;
    }
}

struct ConvolverInfosMessage {
    convolvers: Option<Vec<StagedConvolver>>,
    impulse_length: usize,
    impulse_number_of_channels: usize,
}

struct ConvolverRenderer {
    convolvers: Option<Vec<StagedConvolver>>,
    impulse_length: usize,
    impulse_number_of_channels: usize,
    tail_count: usize,
}

impl AudioProcessor for ConvolverRenderer {
    fn process(
        &mut self,
        inputs: &[AudioRenderQuantum],
        outputs: &mut [AudioRenderQuantum],
        _params: AudioParamValues<'_>,
        _scope: &AudioWorkletGlobalScope,
    ) -> bool {
        // single input/output node
        let input = &inputs[0];
        let output = &mut outputs[0];

        // handle tail time and active processing
        // return early if input is silent and we reached the end of the convolution
        if input.is_silent() {
            if self.tail_count >= self.impulse_length {
                output.make_silent();
                return false;
            }

            self.tail_count += RENDER_QUANTUM_SIZE;
        } else {
            self.tail_count = 0;
        }

        let convolvers = match &mut self.convolvers {
            None => {
                // Match browser behavior: a null response produces silence.
                output.make_silent();
                return false;
            }
            Some(convolvers) => convolvers,
        };

        // https://webaudio.github.io/web-audio-api/#Convolution-channel-configurations
        match (input.number_of_channels(), self.impulse_number_of_channels) {
            (1, 1) => {
                output.set_number_of_channels(1);

                let i = &input.channel_data(0)[..];
                let o = &mut output.channel_data_mut(0)[..];
                let _ = convolvers[0].process(i, o);
            }
            (1, 2) => {
                output.set_number_of_channels(2);

                let i = &input.channel_data(0)[..];

                let o_left = &mut output.channel_data_mut(0)[..];
                let _ = convolvers[0].process(i, o_left);

                let o_right = &mut output.channel_data_mut(1)[..];
                let _ = convolvers[1].process(i, o_right);
            }
            (2, 1) => {
                output.set_number_of_channels(2);

                let i_left = &input.channel_data(0)[..];
                let o_left = &mut output.channel_data_mut(0)[..];
                let _ = convolvers[0].process(i_left, o_left);

                let i_right = &input.channel_data(1)[..];
                let o_right = &mut output.channel_data_mut(1)[..];
                let _ = convolvers[1].process(i_right, o_right);
            }
            (2, 2) => {
                output.set_number_of_channels(2);

                let i_left = &input.channel_data(0)[..];
                let o_left = &mut output.channel_data_mut(0)[..];
                let _ = convolvers[0].process(i_left, o_left);

                let i_right = &input.channel_data(1)[..];
                let o_right = &mut output.channel_data_mut(1)[..];
                let _ = convolvers[1].process(i_right, o_right);
            }
            (2, 4) => {
                output.set_number_of_channels(4);

                let i_left = &input.channel_data(0)[..];

                let o_0 = &mut output.channel_data_mut(0)[..];
                let _ = convolvers[0].process(i_left, o_0);
                let o_1 = &mut output.channel_data_mut(1)[..];
                let _ = convolvers[1].process(i_left, o_1);

                let i_right = &input.channel_data(1)[..];

                let o_2 = &mut output.channel_data_mut(2)[..];
                let _ = convolvers[2].process(i_right, o_2);
                let o_3 = &mut output.channel_data_mut(3)[..];
                let _ = convolvers[3].process(i_right, o_3);

                // mix output back to stereo
                let o_2 = output.channel_data(2).clone();
                let o_3 = output.channel_data(3).clone();

                output
                    .channel_data_mut(0)
                    .iter_mut()
                    .zip(o_2.iter())
                    .for_each(|(l, sl)| *l += *sl);

                output
                    .channel_data_mut(1)
                    .iter_mut()
                    .zip(o_3.iter())
                    .for_each(|(r, sr)| *r += *sr);

                output.set_number_of_channels(2);
            }
            (1, 4) => {
                output.set_number_of_channels(4);

                let i = &input.channel_data(0)[..];

                let o_0 = &mut output.channel_data_mut(0)[..];
                let _ = convolvers[0].process(i, o_0);
                let o_1 = &mut output.channel_data_mut(1)[..];
                let _ = convolvers[1].process(i, o_1);
                let o_2 = &mut output.channel_data_mut(2)[..];
                let _ = convolvers[2].process(i, o_2);
                let o_3 = &mut output.channel_data_mut(3)[..];
                let _ = convolvers[3].process(i, o_3);

                // mix output back to stereo
                let o_2 = output.channel_data(2).clone();
                let o_3 = output.channel_data(3).clone();

                output
                    .channel_data_mut(0)
                    .iter_mut()
                    .zip(o_2.iter())
                    .for_each(|(l, sl)| *l += *sl);

                output
                    .channel_data_mut(1)
                    .iter_mut()
                    .zip(o_3.iter())
                    .for_each(|(r, sr)| *r += *sr);

                output.set_number_of_channels(2);
            }
            _ => unreachable!(),
        }

        true
    }

    fn onmessage(&mut self, msg: &mut dyn Any) {
        if let Some(msg) = msg.downcast_mut::<ConvolverInfosMessage>() {
            let ConvolverInfosMessage {
                convolvers,
                impulse_length,
                impulse_number_of_channels,
            } = msg;
            // Avoid deallocation in the render thread by swapping the convolver.
            std::mem::swap(&mut self.convolvers, convolvers);
            self.impulse_length = *impulse_length;
            self.impulse_number_of_channels = *impulse_number_of_channels;

            return;
        }

        log::warn!("ConvolverRenderer: Dropping incoming message {msg:?}");
    }
}

#[cfg(test)]
mod tests {
    use float_eq::assert_float_eq;
    use std::sync::{Arc, Mutex};

    use crate::context::{BaseAudioContext, OfflineAudioContext};
    use crate::node::{AudioBufferSourceNode, AudioBufferSourceOptions, AudioScheduledSourceNode};

    use super::*;

    #[test]
    fn cleared_response_renders_silence() {
        let mut context = OfflineAudioContext::new(1, 257, 8192.);
        let mut source = context.create_constant_source();
        let mut convolver = context.create_convolver();
        convolver.set_normalize(false);
        convolver.set_buffer(AudioBuffer::from(vec![vec![0.25]], 8192.));
        convolver.clear_buffer();
        assert!(convolver.buffer().is_none());
        source.connect(&convolver);
        convolver.connect(&context.destination());
        source.start();
        let output = context.start_rendering_sync();
        assert_eq!(output.get_channel_data(0), &[0.; 257]);
    }

    #[test]
    fn clearing_response_during_rendering_matches_chrome() {
        let mut context = OfflineAudioContext::new(1, 4096, 8192.);
        let mut source = context.create_constant_source();
        let convolver = Arc::new(Mutex::new(context.create_convolver()));
        {
            let mut node = convolver.lock().unwrap();
            node.set_normalize(false);
            node.set_buffer(AudioBuffer::from(vec![vec![0.25, 0.]], 8192.));
            source.connect(&*node);
            node.connect(&context.destination());
        }
        let clearing = Arc::clone(&convolver);
        context.suspend_sync(2048. / 8192., move |_| {
            clearing.lock().unwrap().clear_buffer();
        });
        source.start();
        let output = context.start_rendering_sync();
        assert_float_eq!(
            &output.get_channel_data(0)[..2048],
            &[0.25; 2048][..],
            abs_all <= 1E-6
        );
        assert_eq!(&output.get_channel_data(0)[2048..], &[0.; 2048]);
        assert!(convolver.lock().unwrap().buffer().is_none());
    }

    #[test]
    #[should_panic]
    fn test_buffer_sample_rate_matches() {
        let context = OfflineAudioContext::new(1, 128, 44100.);

        let ir = vec![1.];
        let ir = AudioBuffer::from(vec![ir; 1], 48000.); // sample_rate differs
        let options = ConvolverOptions {
            buffer: Some(ir),
            ..ConvolverOptions::default()
        };

        let _ = ConvolverNode::new(&context, options);
    }

    #[test]
    #[should_panic]
    fn test_buffer_must_have_1_2_4_channels() {
        let context = OfflineAudioContext::new(1, 128, 48000.);

        let ir = vec![1.];
        let ir = AudioBuffer::from(vec![ir; 3], 48000.); // three channels
        let options = ConvolverOptions {
            buffer: Some(ir),
            ..ConvolverOptions::default()
        };

        let _ = ConvolverNode::new(&context, options);
    }

    #[test]
    fn test_constructor_options_buffer() {
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(1, 10, sample_rate);

        let ir = vec![1.];
        let calibration = 0.00125;
        let channel_data = vec![0., 1., 0., -1., 0.];
        let expected = [0., calibration, 0., -calibration, 0., 0., 0., 0., 0., 0.];

        // identity ir
        let ir = AudioBuffer::from(vec![ir; 1], sample_rate);
        let options = ConvolverOptions {
            buffer: Some(ir),
            ..ConvolverOptions::default()
        };
        let conv = ConvolverNode::new(&context, options);
        conv.connect(&context.destination());

        let buffer = AudioBuffer::from(vec![channel_data; 1], sample_rate);
        let mut src = context.create_buffer_source();
        src.connect(&conv);
        src.set_buffer(buffer);
        src.start();

        let output = context.start_rendering_sync();

        assert_float_eq!(output.get_channel_data(0), &expected[..], abs_all <= 1E-6);
    }

    fn test_convolve(signal: &[f32], impulse_resp: Option<Vec<f32>>, length: usize) -> AudioBuffer {
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(1, length, sample_rate);

        let input = AudioBuffer::from(vec![signal.to_vec()], sample_rate);
        let mut src = AudioBufferSourceNode::new(&context, AudioBufferSourceOptions::default());
        src.set_buffer(input);
        src.start();

        let mut conv = ConvolverNode::new(&context, ConvolverOptions::default());
        if let Some(ir) = impulse_resp {
            conv.set_buffer(AudioBuffer::from(vec![ir.to_vec()], sample_rate));
        }

        src.connect(&conv);
        conv.connect(&context.destination());

        context.start_rendering_sync()
    }

    #[test]
    fn test_null_response_is_silent() {
        let output = test_convolve(&[0., 1., 0., -1., 0.], None, 10);
        let expected = [0.; 10];
        assert_float_eq!(output.get_channel_data(0), &expected[..], abs_all <= 1E-6);
    }

    #[test]
    fn test_empty() {
        let ir = vec![];
        let output = test_convolve(&[0., 1., 0., -1., 0.], Some(ir), 10);
        let expected = [0.; 10];
        assert_float_eq!(output.get_channel_data(0), &expected[..], abs_all <= 1E-6);
    }

    #[test]
    fn test_zeroed() {
        let ir = vec![0., 0., 0., 0., 0., 0.];
        let output = test_convolve(&[0., 1., 0., -1., 0.], Some(ir), 10);
        let expected = [0.; 10];
        assert_float_eq!(output.get_channel_data(0), &expected[..], abs_all <= 1E-6);
    }

    #[test]
    fn test_identity() {
        let ir = vec![1.];
        let calibration = 0.00125;
        let output = test_convolve(&[0., 1., 0., -1., 0.], Some(ir), 10);
        let expected = [0., calibration, 0., -calibration, 0., 0., 0., 0., 0., 0.];
        assert_float_eq!(output.get_channel_data(0), &expected[..], abs_all <= 1E-6);
    }

    #[test]
    fn test_two_id() {
        let ir = vec![1., 1.];
        let calibration = 0.00125;
        let output = test_convolve(&[0., 1., 0., -1., 0.], Some(ir), 10);
        let expected = [
            0.,
            calibration,
            calibration,
            -calibration,
            -calibration,
            0.,
            0.,
            0.,
            0.,
            0.,
        ];
        assert_float_eq!(output.get_channel_data(0), &expected[..], abs_all <= 1E-6);
    }

    #[test]
    fn test_should_have_tail_time() {
        // impulse response of length 256
        const IR_LEN: usize = 256;
        let ir = vec![1.; IR_LEN];

        // unity input signal
        let input = &[1.];

        // render into a buffer of size 512
        let output = test_convolve(input, Some(ir), 512);

        // we expect non-zero output in the range 0 to IR_LEN
        let output = output.channel_data(0).as_slice();
        assert!(!output[..IR_LEN].iter().any(|v| *v <= 1E-6));
        assert_float_eq!(&output[IR_LEN..], &[0.; 512 - IR_LEN][..], abs_all <= 1E-6);
    }

    #[test]
    fn test_channel_config_1_chan_in_1_chan_ir() {
        let number_of_channels = 1;
        let length = 128;
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(number_of_channels, length, sample_rate);

        let input = AudioBuffer::from(vec![vec![1.]], sample_rate);
        let ir = AudioBuffer::from(vec![vec![0., 1.]], sample_rate);

        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(input),
                ..AudioBufferSourceOptions::default()
            },
        );

        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(ir),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );

        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();

        let result = context.start_rendering_sync();

        let mut expected = [0.; 128];
        expected[1] = 1.;

        assert_float_eq!(
            result.get_channel_data(0)[..],
            expected[..],
            abs_all <= 1e-7
        );
    }

    #[test]
    fn test_channel_config_1_chan_in_2_chan_ir() {
        let number_of_channels = 2;
        let length = 128;
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(number_of_channels, length, sample_rate);

        let input = AudioBuffer::from(vec![vec![1.]], sample_rate);
        let ir = AudioBuffer::from(vec![vec![0., 1., 0.], vec![0., 0., 1.]], sample_rate);

        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(input),
                ..AudioBufferSourceOptions::default()
            },
        );

        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(ir),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );

        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();

        let result = context.start_rendering_sync();

        let mut expected_left = [0.; 128];
        expected_left[1] = 1.;

        let mut expected_right = [0.; 128];
        expected_right[2] = 1.;

        assert_eq!(result.number_of_channels(), 2);
        assert_float_eq!(
            result.get_channel_data(0)[..],
            expected_left[..],
            abs_all <= 1e-7
        );
        assert_float_eq!(
            result.get_channel_data(1)[..],
            expected_right[..],
            abs_all <= 1e-7
        );
    }

    #[test]
    fn test_channel_config_2_chan_in_1_chan_ir() {
        let number_of_channels = 2;
        let length = 128;
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(number_of_channels, length, sample_rate);

        let input = AudioBuffer::from(vec![vec![1., 0.], vec![0., 1.]], sample_rate);
        let ir = AudioBuffer::from(vec![vec![0., 1.]], sample_rate);

        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(input),
                ..AudioBufferSourceOptions::default()
            },
        );

        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(ir),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );

        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();

        let result = context.start_rendering_sync();

        let mut expected_left = [0.; 128];
        expected_left[1] = 1.;

        let mut expected_right = [0.; 128];
        expected_right[2] = 1.;

        assert_eq!(result.number_of_channels(), 2);
        assert_float_eq!(
            result.get_channel_data(0)[..],
            expected_left[..],
            abs_all <= 1e-7
        );
        assert_float_eq!(
            result.get_channel_data(1)[..],
            expected_right[..],
            abs_all <= 1e-7
        );
    }

    #[test]
    fn test_channel_config_2_chan_in_2_chan_ir() {
        let number_of_channels = 2;
        let length = 128;
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(number_of_channels, length, sample_rate);

        let input = AudioBuffer::from(vec![vec![1., 0.], vec![0., 1.]], sample_rate);
        let ir = AudioBuffer::from(vec![vec![0., 1., 0.], vec![0., 0., 1.]], sample_rate);

        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(input),
                ..AudioBufferSourceOptions::default()
            },
        );

        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(ir),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );

        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();

        let result = context.start_rendering_sync();

        let mut expected_left = [0.; 128];
        expected_left[1] = 1.;

        let mut expected_right = [0.; 128];
        expected_right[3] = 1.;

        assert_eq!(result.number_of_channels(), 2);
        assert_float_eq!(
            result.get_channel_data(0)[..],
            expected_left[..],
            abs_all <= 1e-7
        );
        assert_float_eq!(
            result.get_channel_data(1)[..],
            expected_right[..],
            abs_all <= 1e-7
        );
    }

    #[test]
    fn test_channel_config_2_chan_in_4_chan_ir() {
        let number_of_channels = 2;
        let length = 128;
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(number_of_channels, length, sample_rate);

        let input = AudioBuffer::from(vec![vec![1., 0.], vec![0., 1.]], sample_rate);
        let ir = AudioBuffer::from(
            vec![
                vec![0., 1., 0., 0., 0.], // in 0 -> out 0
                vec![0., 0., 1., 0., 0.], // in 0 -> out 1
                vec![0., 0., 0., 1., 0.], // in 1 -> out 0
                vec![0., 0., 0., 0., 1.], // in 1 -> out 1
            ],
            sample_rate,
        );

        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(input),
                ..AudioBufferSourceOptions::default()
            },
        );

        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(ir),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );

        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();

        let result = context.start_rendering_sync();

        let mut expected_left = [0.; 128];
        expected_left[1] = 1.;
        expected_left[4] = 1.;

        let mut expected_right = [0.; 128];
        expected_right[2] = 1.;
        expected_right[5] = 1.;

        assert_eq!(result.number_of_channels(), 2);
        assert_float_eq!(
            result.get_channel_data(0)[..],
            expected_left[..],
            abs_all <= 1e-7
        );
        assert_float_eq!(
            result.get_channel_data(1)[..],
            expected_right[..],
            abs_all <= 1e-7
        );
    }

    #[test]
    fn test_channel_config_1_chan_in_4_chan_ir() {
        let number_of_channels = 2;
        let length = 128;
        let sample_rate = 44100.;
        let mut context = OfflineAudioContext::new(number_of_channels, length, sample_rate);

        let input = AudioBuffer::from(vec![vec![1., 0.]], sample_rate);
        let ir = AudioBuffer::from(
            vec![
                vec![0., 1., 0., 0., 0.], // in 0 -> out 0
                vec![0., 0., 1., 0., 0.], // in 0 -> out 1
                vec![0., 0., 0., 1., 0.], // in 0 -> out 0
                vec![0., 0., 0., 0., 1.], // in 0 -> out 1
            ],
            sample_rate,
        );

        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(input),
                ..AudioBufferSourceOptions::default()
            },
        );

        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(ir),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );

        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();

        let result = context.start_rendering_sync();

        let mut expected_left = [0.; 128];
        expected_left[1] = 1.;
        expected_left[3] = 1.;

        let mut expected_right = [0.; 128];
        expected_right[2] = 1.;
        expected_right[4] = 1.;

        assert_eq!(result.number_of_channels(), 2);
        assert_float_eq!(
            result.get_channel_data(0)[..],
            expected_left[..],
            abs_all <= 1e-7
        );
        assert_float_eq!(
            result.get_channel_data(1)[..],
            expected_right[..],
            abs_all <= 1e-7
        );
    }

    /// Deterministic noise in [-1, 1)
    fn noise(length: usize, seed: u64) -> Vec<f32> {
        let mut state = seed;
        (0..length)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 40) as f32 / (1u64 << 23) as f32 - 1.
            })
            .collect()
    }

    /// Decaying noise, shaped like a room response
    fn decaying_noise(length: usize, seed: u64) -> Vec<f32> {
        noise(length, seed)
            .iter()
            .enumerate()
            .map(|(i, v)| v * (1. - i as f32 / length as f32).powi(2))
            .collect()
    }

    /// Direct time-domain convolution in f64 at the given output indices
    fn direct_convolution(signal: &[f32], response: &[f32], indices: &[usize]) -> Vec<f64> {
        indices
            .iter()
            .map(|&n| {
                let first = n.saturating_sub(signal.len() - 1);
                (first..=n.min(response.len() - 1))
                    .map(|k| response[k] as f64 * signal[n - k] as f64)
                    .sum()
            })
            .collect()
    }

    /// Assert that `actual` matches the direct convolution of `signal` and `response` at
    /// `indices`, with a maximum absolute error of 1e-5 times the peak of the expected output.
    fn assert_matches_direct(
        actual: &[f32],
        signal: &[f32],
        response: &[f32],
        indices: &[usize],
        label: &str,
    ) {
        let expected = direct_convolution(signal, response, indices);
        assert_matches_expected(actual, &expected, indices, label);
    }

    fn assert_matches_expected(actual: &[f32], expected: &[f64], indices: &[usize], label: &str) {
        let peak = expected.iter().fold(0f64, |m, v| m.max(v.abs()));
        assert!(peak > 0., "{label}: expected output is silent");
        let (worst, at) = indices
            .iter()
            .zip(expected)
            .map(|(&n, e)| ((actual[n] as f64 - e).abs(), n))
            .fold((0., 0), |m, v| if v.0 > m.0 { v } else { m });
        assert!(
            worst <= 1e-5 * peak,
            "{label}: error {worst:e} at sample {at} exceeds 1e-5 of peak {peak:e}"
        );
    }

    /// Output indices to check: every index for short signals; otherwise a stride plus every
    /// index within 300 samples of each multiple of the head block size times the stage growth
    /// (all stage boundaries), to bound the cost of the direct reference.
    fn check_indices(length: usize) -> Vec<usize> {
        if length <= 40_000 {
            return (0..length).collect();
        }
        let boundary = HEAD_BLOCK_SIZE * STAGE_GROWTH;
        (0..length)
            .filter(|&n| {
                let d = n % boundary;
                n % 61 == 0 || d < 300 || d > boundary - 300
            })
            .collect()
    }

    /// Impulse response lengths below the head block size, at every stage boundary (±1) and
    /// longer than two blocks of the largest stage the length creates.
    fn boundary_lengths() -> Vec<usize> {
        let b1 = HEAD_BLOCK_SIZE * STAGE_GROWTH;
        let b2 = b1 * STAGE_GROWTH;
        let b3 = b2 * STAGE_GROWTH;
        let mut lengths = vec![1, 2, 77, HEAD_BLOCK_SIZE - 1, HEAD_BLOCK_SIZE, HEAD_BLOCK_SIZE + 1];
        for edge in [b1, 2 * b1, b2, 2 * b2, b3, 2 * b3] {
            lengths.extend([edge - 1, edge, edge + 1]);
        }
        // more than two blocks of the largest stage
        lengths.extend([3 * b1 + 77, 3 * b2 + 77]);
        lengths
    }

    /// Run `convolver` over `signal` followed by enough silence to flush the response, with
    /// calls of the given sizes (cycled).
    fn run_staged(
        convolver: &mut StagedConvolver,
        signal: &[f32],
        total: usize,
        calls: &[usize],
    ) -> Vec<f32> {
        let mut input = signal.to_vec();
        input.resize(total, 0.);
        let mut output = vec![0.; total];
        let mut done = 0;
        for &size in calls.iter().cycle() {
            if done == total {
                break;
            }
            let size = size.min(total - done);
            convolver
                .process(&input[done..done + size], &mut output[done..done + size])
                .unwrap();
            done += size;
        }
        output
    }

    #[test]
    fn staged_convolver_matches_direct_convolution() {
        for length in boundary_lengths() {
            let response = decaying_noise(length, 4102 + length as u64);
            // the signal spans several blocks of each stage up to 8192 (capped at about
            // 20000 samples to bound the reference cost); the run continues for the response
            // length after it, so every stage completes blocks that contain the signal
            let signal = noise(length.min(20_000) + 3 * HEAD_BLOCK_SIZE + 5, 99);
            let total = signal.len() + length;
            let indices = check_indices(total);
            let expected = direct_convolution(&signal, &response, &indices);

            for (calls, pattern) in [
                (vec![RENDER_QUANTUM_SIZE], "render quanta"),
                (vec![total], "one call"),
                (vec![1, 127, 300, 5, 1027], "irregular calls"),
            ] {
                let mut convolver = StagedConvolver::new(&response).unwrap();
                let output = run_staged(&mut convolver, &signal, total, &calls);
                assert_matches_expected(
                    &output,
                    &expected,
                    &indices,
                    &format!("length {length}, {pattern}"),
                );
            }
        }
    }

    #[test]
    fn staged_convolver_with_empty_response_is_silent() {
        let mut convolver = StagedConvolver::new(&[]).unwrap();
        let output = run_staged(&mut convolver, &noise(300, 1), 300, &[RENDER_QUANTUM_SIZE]);
        assert_eq!(output, vec![0.; 300]);
    }

    /// Render `signal` (one buffer per channel) through a `ConvolverNode` holding `response`
    /// (one buffer per channel), without normalization.
    fn render_convolver_node(
        signal: &[Vec<f32>],
        response: &[Vec<f32>],
        length: usize,
    ) -> AudioBuffer {
        let sample_rate = 48000.;
        let mut context = OfflineAudioContext::new(2, length, sample_rate);
        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(AudioBuffer::from(signal.to_vec(), sample_rate)),
                ..AudioBufferSourceOptions::default()
            },
        );
        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(AudioBuffer::from(response.to_vec(), sample_rate)),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );
        src.connect(&conv);
        conv.connect(&context.destination());
        src.start();
        context.start_rendering_sync()
    }

    #[test]
    fn convolver_node_matches_direct_convolution() {
        let b1 = HEAD_BLOCK_SIZE * STAGE_GROWTH;
        let b2 = b1 * STAGE_GROWTH;
        for length in [
            HEAD_BLOCK_SIZE + 1,
            2 * b1 - 1,
            2 * b1 + 1,
            2 * b2 + 1,
            3 * b2 + 77,
        ] {
            let response = vec![
                decaying_noise(length, 11 + length as u64),
                decaying_noise(length, 13 + length as u64),
            ];
            let signal = vec![noise(length + 1000, 21), noise(length + 1000, 23)];
            let total = signal[0].len() + length;
            let output = render_convolver_node(&signal, &response, total);
            let indices = check_indices(total);
            for channel in 0..2 {
                assert_matches_direct(
                    output.get_channel_data(channel),
                    &signal[channel],
                    &response[channel],
                    &indices,
                    &format!("length {length}, channel {channel}"),
                );
            }
        }
    }

    #[test]
    fn convolver_node_resumes_after_silence_longer_than_response() {
        // a burst, silence longer than the response (the node stops calling the
        // convolver), then a second burst that does not start on a stage block boundary
        let sample_rate = 48000.;
        let length = 2 * HEAD_BLOCK_SIZE * STAGE_GROWTH + 1;
        let response = decaying_noise(length, 5);
        let first = noise(3000, 31);
        let second = noise(2500, 37);
        let resume = 3000 + length + 5 * RENDER_QUANTUM_SIZE + 3;
        let total = resume + second.len() + length;

        let mut context = OfflineAudioContext::new(1, total, sample_rate);
        let conv = ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(AudioBuffer::from(vec![response.clone()], sample_rate)),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        );
        for (signal, start) in [(&first, 0), (&second, resume)] {
            let mut src = AudioBufferSourceNode::new(
                &context,
                AudioBufferSourceOptions {
                    buffer: Some(AudioBuffer::from(vec![signal.clone()], sample_rate)),
                    ..AudioBufferSourceOptions::default()
                },
            );
            src.connect(&conv);
            src.start_at(start as f64 / sample_rate as f64);
        }
        conv.connect(&context.destination());
        let output = context.start_rendering_sync();

        let mut signal = vec![0.; resume + second.len()];
        signal[..first.len()].copy_from_slice(&first);
        signal[resume..].copy_from_slice(&second);
        assert_matches_direct(
            output.get_channel_data(0),
            &signal,
            &response,
            &check_indices(total),
            "burst, silence, burst",
        );
    }

    #[test]
    fn replacing_response_during_rendering_starts_from_empty_state() {
        // after `set_buffer`, the output is the new response applied to the input from the
        // replacement on; the previous response's tail is discarded
        let sample_rate = 48000.;
        let length = 2 * HEAD_BLOCK_SIZE * STAGE_GROWTH + 1;
        let old_response = decaying_noise(length, 41);
        let new_response = decaying_noise(length, 43);
        let swap = 20 * RENDER_QUANTUM_SIZE;
        let signal = noise(swap + 4000, 47);
        let total = signal.len() + length;

        let mut context = OfflineAudioContext::new(1, total, sample_rate);
        let mut src = AudioBufferSourceNode::new(
            &context,
            AudioBufferSourceOptions {
                buffer: Some(AudioBuffer::from(vec![signal.clone()], sample_rate)),
                ..AudioBufferSourceOptions::default()
            },
        );
        let conv = Arc::new(Mutex::new(ConvolverNode::new(
            &context,
            ConvolverOptions {
                buffer: Some(AudioBuffer::from(vec![old_response.clone()], sample_rate)),
                disable_normalization: true,
                ..ConvolverOptions::default()
            },
        )));
        src.connect(&*conv.lock().unwrap());
        conv.lock().unwrap().connect(&context.destination());
        let replacing = Arc::clone(&conv);
        let replacement = new_response.clone();
        context.suspend_sync(swap as f64 / sample_rate as f64, move |_| {
            replacing
                .lock()
                .unwrap()
                .set_buffer(AudioBuffer::from(vec![replacement], sample_rate));
        });
        src.start();
        let output = context.start_rendering_sync();
        let output = output.get_channel_data(0);

        assert_matches_direct(
            &output[..swap],
            &signal[..swap],
            &old_response,
            &check_indices(swap),
            "before replacement",
        );
        let after = &output[swap..];
        assert_matches_direct(
            after,
            &signal[swap..],
            &new_response,
            &check_indices(after.len()),
            "after replacement",
        );
    }
}
