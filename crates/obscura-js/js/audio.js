const _decodeAudioData = (() => {
  const ops = __obscuraCore.ops;
  const weakGet = Function.call.bind(WeakMap.prototype.get);
  const weakSet = Function.call.bind(WeakMap.prototype.set);
  const weakHas = Function.call.bind(WeakMap.prototype.has);
  const Bytes = Uint8Array;
  const Floats = Float32Array;
  const floatFrom = Floats.from.bind(Floats);
  const typedArray = Object.getPrototypeOf(Bytes.prototype);
  const getAccessor = (prototype, key) => Function.call.bind(Object.getOwnPropertyDescriptor(prototype, key).get);
  const arrayType = getAccessor(typedArray, Symbol.toStringTag);
  const arrayBuffer = getAccessor(typedArray, "buffer");
  const arrayOffset = getAccessor(typedArray, "byteOffset");
  const arrayBytesLength = getAccessor(typedArray, "byteLength");
  const bufferBytesLength = getAccessor(ArrayBuffer.prototype, "byteLength");
  const transfer = Function.call.bind(ArrayBuffer.prototype.transfer);
  const contexts = new WeakMap();
  const nodes = new WeakMap();
  const params = new WeakMap();
  const buffers = new WeakMap();
  const waves = new WeakMap();
  const completions = new WeakMap();
  const handlers = new WeakMap();
  const internal = {};
  const get = (map, receiver) => {
    const value = weakGet(map, receiver);
    if (value === undefined) throw new TypeError("Illegal invocation");
    return value;
  };
  const disallowed = () => { throw new TypeError("Illegal constructor"); };
  const unsupported = () => { throw new DOMException("This audio operation is unavailable.", "NotSupportedError"); };
  const required = (actual, minimum) => {
    if (actual < minimum) throw new TypeError(`At least ${minimum} argument(s) required.`);
  };
  const finite = (value) => {
    const number = +value;
    if (!Number.isFinite(number)) throw new TypeError("The provided value is non-finite.");
    return number;
  };
  const float = value => finite(Math.fround(finite(value)));
  const uint = value => (+value) >>> 0;
  const number = value => {
    const result = finite(value);
    if (result < 0) throw new RangeError("The provided value must be non-negative.");
    return result;
  };
  const time = value => number(value);
  const dictionary = value => {
    if (value == null) return {};
    if (typeof value !== "object" && typeof value !== "function") throw new TypeError("Expected an options dictionary.");
    return value;
  };
  const enumValue = (values, value) => {
    const index = values.indexOf(String(value));
    if (index === -1) throw new TypeError("Invalid enumeration value.");
    return index;
  };
  const nativeError = error => {
    const [, name, message] = /^(\w+)(?: - |: )([\s\S]*)$/.exec(error.message) || [];
    if (name === "TypeError") throw new TypeError(message);
    if (name === "RangeError") throw new RangeError(message);
    throw new DOMException(message || "Audio processing failed.", name || "OperationError");
  };
  const call = (operation, ...args) => {
    try { return operation(...args); }
    catch (error) { return nativeError(error); }
  };
  const floatArray = values => floatFrom(values, float);
  const asBytes = array => {
    const buffer = arrayBuffer(array);
    bufferBytesLength(buffer);
    return new Bytes(buffer, arrayOffset(array), arrayBytesLength(array));
  };
  const arrayBytes = (array, type) => {
    if (arrayType(array) !== type) throw new TypeError(`Expected a ${type}.`);
    return asBytes(array);
  };
  function eventHandler(prototype, map, type) {
    const key = "on" + type;
    const accessors = Object.getOwnPropertyDescriptor({
      get [key]() { get(map, this); return weakGet(handlers, this)?.get(type) ?? null; },
      set [key](value) {
        get(map, this);
        let values = weakGet(handlers, this);
        if (!values) weakSet(handlers, this, values = new Map());
        const previous = values.get(type);
        if (previous) _eventTargetRemove(this, type, previous);
        if (typeof value === "function") {
          values.set(type, value);
          _eventTargetAdd(this, type, value);
        } else {
          values.delete(type);
        }
      }
    }, key);
    Object.defineProperty(prototype, key, {configurable: true, get: accessors.get, set: accessors.set});
  }

  class AudioBuffer {
    constructor(options) {
      required(arguments.length, 1);
      options = dictionary(options);
      const length = uint(options.length);
      const sampleRate = float(options.sampleRate);
      const channels = uint(options.numberOfChannels ?? 1);
      if (channels < 1 || channels > 32 || !length || sampleRate < 3000 || sampleRate > 768000
          || channels * length > 32 * 1024 * 1024) {
        throw new DOMException("Unsupported audio buffer dimensions.", "NotSupportedError");
      }
      registerBuffer(this, { channels, length, sampleRate, data: new Array(channels), native: null });
    }
    get numberOfChannels() { return get(buffers, this).channels; }
    get length() { return get(buffers, this).length; }
    get sampleRate() { return get(buffers, this).sampleRate; }
    get duration() { const b = get(buffers, this); return b.length / b.sampleRate; }
    getChannelData(channelNumber) {
      const buffer = get(buffers, this);
      required(arguments.length, 1);
      return channel(buffer, channelNumber);
    }
    copyFromChannel(destination, channelNumber, startInChannel = 0) {
      const buffer = get(buffers, this);
      required(arguments.length, 2);
      arrayBytes(destination, "Float32Array");
      const start = uint(startInChannel);
      const input = channel(buffer, channelNumber);
      if (start < buffer.length) destination.set(input.subarray(start, start + destination.length));
    }
    copyToChannel(source, channelNumber, startInChannel = 0) {
      const buffer = get(buffers, this);
      required(arguments.length, 2);
      arrayBytes(source, "Float32Array");
      const start = uint(startInChannel);
      const output = channel(buffer, channelNumber);
      if (start < buffer.length) output.set(source.subarray(0, buffer.length - start), start);
    }
  }

  function channel(buffer, index) {
    index = uint(index);
    if (index >= buffer.channels) throw new DOMException("Channel index is outside the buffer.", "IndexSizeError");
    const cached = buffer.data[index];
    if (cached?.byteLength === buffer.length * 4) return cached;
    const samples = buffer.native
      ? new Floats(call(ops.op_audio_buffer_read, buffer.native, index).buffer)
      : new Floats(buffer.length);
    buffer.data[index] = samples;
    return samples;
  }
  function wrapBuffer(native) {
    const [channels, length, sampleRate] = ops.op_audio_buffer_info(native);
    const buffer = Object.create(AudioBuffer.prototype);
    registerBuffer(buffer, { channels, length, sampleRate, data: new Array(channels), native });
    return buffer;
  }
  function snapshotAudioBuffer() {
    return acquireBuffer(this);
  }
  function registerBuffer(object, data) {
    weakSet(buffers, object, data);
    ops.op_audio_buffer_reader?.(object, snapshotAudioBuffer);
  }
  function acquireBuffer(object) {
    const buffer = get(buffers, object);
    if (!buffer.native) {
      buffer.native = call(ops.op_audio_buffer, buffer.channels, buffer.length, buffer.sampleRate);
    }
    for (let index = 0; index < buffer.channels; index++) {
      const samples = buffer.data[index];
      if (samples && arrayBytesLength(samples) === buffer.length * 4) {
        call(ops.op_audio_buffer_write, buffer.native, index, asBytes(samples));
      }
    }
    return buffer.native;
  }
  function decodeAudioData(rate, data, success, failure) {
    let length;
    try { length = bufferBytesLength(data); }
    catch (_) { return Promise.reject(new TypeError("Expected an ArrayBuffer.")); }
    if (length > 128 * 1024 * 1024) {
      return Promise.reject(new DOMException("The encoded audio data is too large.", "EncodingError"));
    }
    let bytes;
    try { bytes = new Bytes(transfer(data)); }
    catch (_) { return Promise.reject(new DOMException("The audio data is detached.", "DataCloneError")); }
    return ops.op_audio_decode(bytes, rate).then(
      native => {
        const buffer = wrapBuffer(native);
        if (typeof success === "function") success(buffer);
        return buffer;
      },
      error => {
        try { nativeError(error); }
        catch (error) {
          if (typeof failure === "function") failure(error);
          throw error;
        }
      }
    );
  }

  class AudioParam {
    constructor() { disallowed(); }
    get value() { return param(this, "value"); }
    set value(value) { param(this, "set", float(value)); }
    get defaultValue() { return param(this, "defaultValue"); }
    get minValue() { return param(this, "minValue"); }
    get maxValue() { return param(this, "maxValue"); }
    get automationRate() { return param(this, "automationRate"); }
    set automationRate(value) { param(this, "rate", enumValue(["a-rate", "k-rate"], value)); }
    setValueAtTime(value, startTime) {
      param(this, "setValueAtTime", float(value), time(startTime)); return this;
    }
    linearRampToValueAtTime(value, endTime) {
      param(this, "linearRampToValueAtTime", float(value), time(endTime)); return this;
    }
    exponentialRampToValueAtTime(value, endTime) {
      param(this, "exponentialRampToValueAtTime", float(value), time(endTime)); return this;
    }
    setTargetAtTime(value, startTime, timeConstant) {
      param(this, "setTargetAtTime", float(value), time(startTime), number(timeConstant)); return this;
    }
    setValueCurveAtTime(values, startTime, duration) {
      const p = get(params, this);
      const curve = floatArray(values);
      call(ops.op_audio_param_curve, p, asBytes(curve), time(startTime), number(duration));
      return this;
    }
    cancelScheduledValues(cancelTime) {
      param(this, "cancelScheduledValues", time(cancelTime)); return this;
    }
    cancelAndHoldAtTime(cancelTime) {
      param(this, "cancelAndHoldAtTime", time(cancelTime)); return this;
    }
  }
  function param(receiver, action, a = 0, b = 0, c = 0) {
    return call(ops.op_audio_param, get(params, receiver), action, a, b, c);
  }
  function property(object, name, value) {
    return call(ops.op_audio_node_property, get(nodes, object).native, name, value);
  }
  const mode = ["max", "clamped-max", "explicit"];
  const interpretation = ["speakers", "discrete"];

  class AudioNode extends EventTarget {
    constructor(key, context, kind, option) {
      if (key !== internal) disallowed();
      super();
      const native = call(ops.op_audio_node, get(contexts, context).native, kind, option);
      weakSet(nodes, this, { context, kind, native, params: new Map() });
    }
    get context() { return get(nodes, this).context; }
    get numberOfInputs() { return property(this, "numberOfInputs"); }
    get numberOfOutputs() { return property(this, "numberOfOutputs"); }
    get channelCount() { return property(this, "channelCount"); }
    set channelCount(value) { property(this, "channelCount", uint(value)); }
    get channelCountMode() { return mode[property(this, "channelCountMode")]; }
    set channelCountMode(value) { property(this, "channelCountMode", enumValue(mode, value)); }
    get channelInterpretation() { return interpretation[property(this, "channelInterpretation")]; }
    set channelInterpretation(value) { property(this, "channelInterpretation", enumValue(interpretation, value)); }
    connect(destination, output = 0, input = 0) {
      const { native } = get(nodes, this);
      const target = weakGet(nodes, destination);
      const p = weakGet(params, destination);
      if (!target && !p || p && arguments.length > 2) throw new TypeError("Expected an AudioNode or AudioParam.");
      call(ops.op_audio_connect, native, target?.native, p, uint(output), uint(input), true);
      return target ? destination : undefined;
    }
    disconnect(...args) {
      const { native } = get(nodes, this);
      if (!args.length || typeof args[0] === "number") {
        call(ops.op_audio_connect, native, undefined, undefined, args.length ? uint(args[0]) : undefined, undefined, false);
        return;
      }
      const target = weakGet(nodes, args[0]);
      const p = weakGet(params, args[0]);
      if (!target && !p || p && args.length > 2) throw new TypeError("Expected an AudioNode or AudioParam.");
      call(ops.op_audio_connect, native, target?.native, p,
        args.length > 1 ? uint(args[1]) : undefined, args.length > 2 ? uint(args[2]) : undefined, false);
    }
  }
  class AudioScheduledSourceNode extends AudioNode {
    start(when = 0) { startSource(this, time(when)); }
    stop(when = 0) {
      const data = get(nodes, this);
      const ctx = get(contexts, data.context);
      call(ops.op_audio_schedule_source, ctx.native, data.native, time(when), 0, undefined, undefined);
    }
  }
  eventHandler(AudioScheduledSourceNode.prototype, nodes, "ended");
  function startSource(object, when, offset = 0, duration) {
    const data = get(nodes, object);
    if (data.started) throw new DOMException("The source has already started.", "InvalidStateError");
    const ctx = get(contexts, data.context);
    if (data.buffer) call(ops.op_audio_node_buffer, data.native, acquireBuffer(data.buffer));
    const id = ++ctx.sourceId;
    call(ops.op_audio_schedule_source, ctx.native, data.native, when, offset, duration, id);
    data.started = true;
    ctx.sources.set(id, object);
  }
  function nodeOptions(node, options, attributes = []) {
    for (const key of ["channelCount", "channelCountMode", "channelInterpretation", ...attributes]) {
      if (options[key] !== undefined) node[key] = options[key];
    }
  }
  function nodeParams(node, options, names) {
    for (const name of names) if (options[name] !== undefined) node[name].value = options[name];
  }
  function nodeData(receiver, kind) {
    const data = get(nodes, receiver);
    if (data.kind !== kind) throw new TypeError("Illegal invocation");
    return data;
  }
  function parameters(Type, names) {
    for (const name of names) {
      const accessors = Object.getOwnPropertyDescriptor({
        get [name]() {
          const data = nodeData(this, Type.name);
          if (!data.params.has(name)) {
            const p = Object.create(AudioParam.prototype);
            weakSet(params, p, call(ops.op_audio_node_param, data.native, name));
            data.params.set(name, p);
          }
          return data.params.get(name);
        }
      }, name);
      Object.defineProperty(Type.prototype, name, {configurable: true, get: accessors.get});
    }
  }
  function attributes(Type, entries) {
    for (const [name, conversion] of Object.entries(entries)) {
      const enumeration = Array.isArray(conversion);
      const accessors = Object.getOwnPropertyDescriptor({
        get [name]() {
          nodeData(this, Type.name);
          const value = property(this, name);
          return enumeration ? conversion[value] : value;
        },
        set [name](value) {
          nodeData(this, Type.name);
          property(this, name, enumeration ? enumValue(conversion, value) : conversion(value));
        },
      }, name);
      Object.defineProperty(Type.prototype, name, {configurable: true, get: accessors.get, set: conversion ? accessors.set : undefined});
    }
  }
  class AudioDestinationNode extends AudioNode {}
  attributes(AudioDestinationNode, { maxChannelCount: null });

  class GainNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "GainNode", 0);
      options = dictionary(options);
      nodeOptions(this, options); nodeParams(this, options, ["gain"]);
    }
  }
  parameters(GainNode, ["gain"]);
  class OscillatorNode extends AudioScheduledSourceNode {
    constructor(context, options = {}) {
      super(internal, context, "OscillatorNode", 0);
      options = dictionary(options);
      nodeOptions(this, options);
      if (options.periodicWave !== undefined) this.setPeriodicWave(options.periodicWave);
      else if (options.type !== undefined) this.type = options.type;
      nodeParams(this, options, ["frequency", "detune"]);
    }
    setPeriodicWave(wave) {
      const { native } = get(nodes, this);
      call(ops.op_audio_oscillator_wave, native, get(waves, wave));
    }
  }
  attributes(OscillatorNode, { type: ["sine", "square", "sawtooth", "triangle", "custom"] });
  parameters(OscillatorNode, ["frequency", "detune"]);
  class BiquadFilterNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "BiquadFilterNode", 0);
      options = dictionary(options);
      nodeOptions(this, options, ["type"]); nodeParams(this, options, ["frequency", "detune", "Q", "gain"]);
    }
    getFrequencyResponse(frequencyHz, magResponse, phaseResponse) {
      const { native } = get(nodes, this);
      const frequencies = arrayBytes(frequencyHz, "Float32Array");
      const magnitudes = arrayBytes(magResponse, "Float32Array");
      const phases = arrayBytes(phaseResponse, "Float32Array");
      if (magnitudes.byteLength !== frequencies.byteLength || phases.byteLength !== frequencies.byteLength) {
        throw new DOMException("Audio response arrays must have the same length.", "InvalidAccessError");
      }
      const response = call(ops.op_audio_frequency_response, native, frequencies);
      magnitudes.set(response.subarray(0, frequencies.byteLength));
      phases.set(response.subarray(frequencies.byteLength));
    }
  }
  attributes(BiquadFilterNode,
    { type: ["lowpass", "highpass", "bandpass", "notch", "allpass", "peaking", "lowshelf", "highshelf"] });
  parameters(BiquadFilterNode, ["frequency", "detune", "Q", "gain"]);
  class AudioBufferSourceNode extends AudioScheduledSourceNode {
    constructor(context, options = {}) {
      super(internal, context, "AudioBufferSourceNode", 0);
      options = dictionary(options);
      nodeOptions(this, options, ["buffer", "loop", "loopStart", "loopEnd"]);
      nodeParams(this, options, ["playbackRate", "detune"]);
    }
    get buffer() { return get(nodes, this).buffer ?? null; }
    set buffer(buffer) {
      const data = get(nodes, this);
      if (buffer != null && !weakHas(buffers, buffer)) throw new TypeError("Expected an AudioBuffer.");
      if (buffer != null && data.bufferAssigned) throw new DOMException("A buffer was already assigned.", "InvalidStateError");
      if (data.started) call(ops.op_audio_node_buffer, data.native, buffer == null ? undefined : acquireBuffer(buffer));
      if (buffer != null) data.bufferAssigned = true;
      data.buffer = buffer;
    }
    start(when = 0, offset = 0, duration) {
      startSource(this, time(when), number(offset), duration === undefined ? undefined : number(duration));
    }
  }
  attributes(AudioBufferSourceNode, { loop: Boolean, loopStart: finite, loopEnd: finite });
  parameters(AudioBufferSourceNode, ["playbackRate", "detune"]);

  class StereoPannerNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "StereoPannerNode", 0);
      options = dictionary(options);
      nodeOptions(this, options); nodeParams(this, options, ["pan"]);
    }
  }
  parameters(StereoPannerNode, ["pan"]);
  const compressorParams = ["threshold", "knee", "ratio", "attack", "release"];
  class DynamicsCompressorNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "DynamicsCompressorNode", 0);
      options = dictionary(options);
      nodeOptions(this, options); nodeParams(this, options, compressorParams);
    }
  }
  attributes(DynamicsCompressorNode, { reduction: null });
  parameters(DynamicsCompressorNode, compressorParams);
  class DelayNode extends AudioNode {
    constructor(context, options = {}) {
      options = dictionary(options);
      super(internal, context, "DelayNode", finite(options.maxDelayTime ?? 1));
      nodeOptions(this, options); nodeParams(this, options, ["delayTime"]);
    }
  }
  parameters(DelayNode, ["delayTime"]);
  class AnalyserNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "AnalyserNode", 0);
      options = dictionary(options);
      nodeOptions(this, options, ["fftSize", "smoothingTimeConstant"]);
      const min = options.minDecibels;
      const max = options.maxDecibels;
      if (max !== undefined && max > this.minDecibels) this.maxDecibels = max;
      if (min !== undefined) this.minDecibels = min;
      if (max !== undefined) this.maxDecibels = max;
    }
    getFloatTimeDomainData(array) { analyse(this, "getFloatTimeDomainData", array, "Float32Array"); }
    getByteTimeDomainData(array) { analyse(this, "getByteTimeDomainData", array, "Uint8Array"); }
    getFloatFrequencyData(array) { analyse(this, "getFloatFrequencyData", array, "Float32Array"); }
    getByteFrequencyData(array) { analyse(this, "getByteFrequencyData", array, "Uint8Array"); }
  }
  function analyse(node, method, array, type) {
    call(ops.op_audio_analyse, get(nodes, node).native, method, arrayBytes(array, type));
  }
  attributes(AnalyserNode, {
    fftSize: uint, frequencyBinCount: null, smoothingTimeConstant: finite, minDecibels: finite, maxDecibels: finite
  });
  class ConvolverNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "ConvolverNode", 0);
      options = dictionary(options);
      nodeOptions(this, options);
      if (options.disableNormalization !== undefined) this.normalize = !options.disableNormalization;
      if (options.buffer !== undefined) this.buffer = options.buffer;
    }
    get buffer() { return get(nodes, this).buffer ?? null; }
    set buffer(buffer) {
      const data = get(nodes, this);
      if (buffer != null && !weakHas(buffers, buffer)) throw new TypeError("Expected an AudioBuffer.");
      call(ops.op_audio_node_buffer, data.native, buffer == null ? undefined : acquireBuffer(buffer));
      data.buffer = buffer;
    }
  }
  attributes(ConvolverNode, { normalize: Boolean });
  class WaveShaperNode extends AudioNode {
    constructor(context, options = {}) {
      super(internal, context, "WaveShaperNode", 0);
      nodeOptions(this, dictionary(options), ["curve", "oversample"]);
    }
    get curve() { return get(nodes, this).curve?.slice() ?? null; }
    set curve(value) {
      const data = get(nodes, this);
      const curve = value == null ? null : floatArray(value);
      if (curve && curve.length < 2) throw new DOMException("At least two samples are required.", "InvalidAccessError");
      call(ops.op_audio_shape, data.native, curve ? asBytes(curve) : undefined);
      data.curve = curve;
    }
  }
  attributes(WaveShaperNode, { oversample: ["none", "2x", "4x"] });
  class ChannelMergerNode extends AudioNode {
    constructor(context, options = {}) {
      options = dictionary(options);
      super(internal, context, "ChannelMergerNode", uint(options.numberOfInputs ?? 6));
      nodeOptions(this, options);
    }
  }
  class ChannelSplitterNode extends AudioNode {
    constructor(context, options = {}) {
      options = dictionary(options);
      super(internal, context, "ChannelSplitterNode", uint(options.numberOfOutputs ?? 6));
      nodeOptions(this, options);
    }
  }
  class ConstantSourceNode extends AudioScheduledSourceNode {
    constructor(context, options = {}) {
      super(internal, context, "ConstantSourceNode", 0);
      options = dictionary(options);
      nodeOptions(this, options); nodeParams(this, options, ["offset"]);
    }
  }
  parameters(ConstantSourceNode, ["offset"]);

  class PeriodicWave {
    constructor(context, options = {}) {
      const { native } = get(contexts, context);
      options = dictionary(options);
      let real = options.real === undefined ? null : floatArray(options.real);
      let imag = options.imag === undefined ? null : floatArray(options.imag);
      if (!real && !imag) { real = new Floats(2); imag = Floats.of(0, 1); }
      if (!real) real = new Floats(imag.length);
      if (!imag) imag = new Floats(real.length);
      weakSet(waves, this, call(ops.op_audio_wave, native, asBytes(real), asBytes(imag), !!options.disableNormalization));
    }
  }

  class BaseAudioContext extends EventTarget {
    constructor(key) {
      if (key !== internal) disallowed();
      super();
    }
    get destination() { return get(contexts, this).destination; }
    get sampleRate() { return get(contexts, this).rate; }
    get currentTime() { return ops.op_audio_time(get(contexts, this).native); }
    get state() { return get(contexts, this).state; }
    get listener() { get(contexts, this); return unsupported(); }
    get audioWorklet() { get(contexts, this); return unsupported(); }
    createBuffer(numberOfChannels, length, sampleRate) {
      get(contexts, this);
      required(arguments.length, 3);
      return new AudioBuffer({ numberOfChannels, length, sampleRate });
    }
    createAnalyser() { return new AnalyserNode(this); }
    createBiquadFilter() { return new BiquadFilterNode(this); }
    createBufferSource() { return new AudioBufferSourceNode(this); }
    createChannelMerger(numberOfInputs = 6) { return new ChannelMergerNode(this, { numberOfInputs }); }
    createChannelSplitter(numberOfOutputs = 6) { return new ChannelSplitterNode(this, { numberOfOutputs }); }
    createConstantSource() { return new ConstantSourceNode(this); }
    createConvolver() { return new ConvolverNode(this); }
    createDelay(maxDelayTime = 1) { return new DelayNode(this, { maxDelayTime }); }
    createDynamicsCompressor() { return new DynamicsCompressorNode(this); }
    createGain() { return new GainNode(this); }
    createIIRFilter(feedforward, feedback) { get(contexts, this); return unsupported(); }
    createOscillator() { return new OscillatorNode(this); }
    createPanner() { get(contexts, this); return unsupported(); }
    createPeriodicWave(real, imag, constraints = {}) {
      required(arguments.length, 2);
      return new PeriodicWave(this, { ...dictionary(constraints), real, imag });
    }
    createScriptProcessor() { get(contexts, this); return unsupported(); }
    createStereoPanner() { return new StereoPannerNode(this); }
    createWaveShaper() { return new WaveShaperNode(this); }
    decodeAudioData(audioData, successCallback = null, errorCallback = null) {
      return decodeAudioData(get(contexts, this).rate, audioData, successCallback, errorCallback);
    }
  }
  eventHandler(BaseAudioContext.prototype, contexts, "statechange");

  class OfflineAudioCompletionEvent extends Event {
    constructor(type, options) {
      required(arguments.length, 2);
      super(type, options);
      const { renderedBuffer } = dictionary(options);
      if (!weakHas(buffers, renderedBuffer)) throw new TypeError("Expected an AudioBuffer.");
      weakSet(completions, this, renderedBuffer);
    }
    get renderedBuffer() { return get(completions, this); }
  }
  function dispatch(target, event) {
    _eventSetAdd(ops.__obscura_eventTrust, event);
    _eventTargetDispatch(target, event);
  }
  function ended(context) {
    for (const id of ops.op_audio_ended(context.native)) {
      const source = context.sources.get(id);
      if (source) dispatch(source, new Event("ended"));
      context.sources.delete(id);
    }
  }
  class OfflineAudioContext extends BaseAudioContext {
    constructor(contextOptions, ...rest) {
      super(internal);
      required(arguments.length, 1);
      const options = rest.length ? { numberOfChannels: contextOptions, length: rest[0], sampleRate: rest[1] }
        : dictionary(contextOptions);
      const channels = uint(options.numberOfChannels ?? 1);
      const length = uint(options.length);
      const rate = float(options.sampleRate);
      const native = call(ops.op_audio_context, channels, length, rate);
      const context = { length, rate, native, destination: null, started: false, state: "suspended", sourceId: 0, sources: new Map() };
      weakSet(contexts, this, context);
      context.destination = new AudioDestinationNode(internal, this, "AudioDestinationNode", 0);
    }
    get length() { return get(contexts, this).length; }
    async startRendering() {
      const context = get(contexts, this);
      if (context.started) throw new DOMException("The context has already started rendering.", "InvalidStateError");
      context.started = true;
      context.state = "running";
      const rendering = ops.op_audio_render(context.native);
      queueMicrotask(() => dispatch(this, new Event("statechange")));
      let native;
      try { native = await rendering; }
      catch (error) {
        context.state = "closed";
        context.sources.clear();
        return nativeError(error);
      }
      context.state = "closed";
      ended(context);
      context.sources.clear();
      const renderedBuffer = wrapBuffer(native);
      dispatch(this, new Event("statechange"));
      dispatch(this, new OfflineAudioCompletionEvent("complete", { renderedBuffer }));
      return renderedBuffer;
    }
    async suspend(suspendTime) {
      const context = get(contexts, this);
      required(arguments.length, 1);
      const at = finite(suspendTime);
      try { await ops.op_audio_suspend(context.native, at); }
      catch (error) { return nativeError(error); }
      context.state = "suspended";
      ended(context);
      dispatch(this, new Event("statechange"));
    }
    async resume() {
      const context = get(contexts, this);
      if (!context.started || context.state === "closed") {
        throw new DOMException("The context is outside its rendering interval.", "InvalidStateError");
      }
      if (context.state === "running") return;
      context.state = "running";
      const resumed = ops.op_audio_resume(context.native);
      queueMicrotask(() => dispatch(this, new Event("statechange")));
      try { await resumed; }
      catch (error) { return nativeError(error); }
    }
  }
  eventHandler(OfflineAudioContext.prototype, contexts, "complete");

  for (const Type of [AudioBuffer, AudioParam, AudioNode, AudioScheduledSourceNode,
      AudioDestinationNode, GainNode, OscillatorNode, BiquadFilterNode, AudioBufferSourceNode, StereoPannerNode,
      DynamicsCompressorNode, DelayNode, AnalyserNode, ConvolverNode, WaveShaperNode, ChannelMergerNode,
      ChannelSplitterNode, ConstantSourceNode, PeriodicWave, BaseAudioContext, OfflineAudioCompletionEvent, OfflineAudioContext]) {
    Object.defineProperty(globalThis, Type.name, { value: Type, writable: true, configurable: true });
  }
  return decodeAudioData;
})();
