const _triggerToken = Symbol();
const _triggerRanges = new WeakMap();
const _triggerLists = new WeakMap();
const _triggerData = new WeakMap();
const _animationTriggers = new WeakMap();
const _triggerBehaviors = new Set(['none','play','pause','reset','play-once','play-forwards','play-backwards','replay']);

function _triggerAnimation(animation, change, value) {
  if (!(animation instanceof Animation)) {
    const member = animation && typeof animation === 'object' && _documentRealmMember(animation, 'triggerAnimation');
    if (member) return member.call(animation, change, value);
    throw new TypeError('Expected an Animation');
  }
  const previous = _animationTriggers.get(animation);
  if (change) {
    if (value) _animationTriggers.set(animation, value);
    else _animationTriggers.delete(animation);
  }
  return previous;
}

class TimelineTriggerRange {
  constructor(token, options) {
    if (token !== _triggerToken) throw new TypeError('Illegal constructor');
    const timeline = options.timeline ?? document.timeline;
    if (!(timeline instanceof AnimationTimeline)) {
      const verify = timeline && typeof timeline === 'object' && _documentRealmMember(timeline, 'isAnimationTimeline');
      if (!verify || !verify.call(timeline)) throw new TypeError('Expected an animation timeline');
    }
    const bounds = {};
    for (const end of [false, true]) {
      const suffix = end ? 'End' : 'Start';
      const entry = 'activationRange' + suffix, active = 'activeRange' + suffix;
      const check = (value, auto) => {
        if (auto && value === 'auto') return {value, text:value};
        const text = _animationRangeText(value, end);
        return {value:typeof value === 'object' && value !== null ? {...value} : String(value), text};
      };
      const entryValue = options[entry], activeValue = options[active];
      bounds[entry] = check(entryValue ?? (activeValue === 'auto' ? 'normal' : activeValue) ?? 'normal', false);
      bounds[active] = check(activeValue ?? entryValue ?? 'auto', true);
    }
    _triggerRanges.set(this, {timeline, bounds});
  }
  get timeline() { return _triggerRanges.get(this).timeline; }
}
for (const key of ['activationRangeStart','activationRangeEnd','activeRangeStart','activeRangeEnd']) {
  Object.defineProperty(TimelineTriggerRange.prototype, key, Object.getOwnPropertyDescriptor({
    get [key]() {
      const value = _triggerRanges.get(this).bounds[key].value;
      return typeof value === 'object' ? {...value} : value;
    }}, key));
}

class TimelineTriggerRangeList {
  constructor(token, ranges) {
    if (token !== _triggerToken) throw new TypeError('Illegal constructor');
    _triggerLists.set(this, ranges);
    ranges.forEach((range, index) => Object.defineProperty(this, index, {value:range, enumerable:true}));
  }
  get length() { return _triggerLists.get(this).length; }
  item(index) { return _triggerLists.get(this)[index >>> 0] ?? null; }
  entries() { return _triggerLists.get(this).entries(); }
  keys() { return _triggerLists.get(this).keys(); }
  values() { return _triggerLists.get(this).values(); }
  [Symbol.iterator]() { return this.values(); }
  forEach(fn, self) { _triggerLists.get(this).forEach((value, index) => fn.call(self, value, index, this)); }
}

function _triggerRangeState(range, previous) {
  if (!range) return previous;
  const {timeline, bounds} = _triggerRanges.get(range);
  if (!timeline._metrics) return timeline.currentTime === null ? previous : 'active';
  const activate = timeline._metrics(bounds.activationRangeStart.text, bounds.activationRangeEnd.text);
  const time = activate?.progress;
  if (time == null) return previous;
  const span = activate.cover[1] - activate.cover[0];
  // Blink compares trigger boundaries within one fixed-point layout unit (1/64 CSS px).
  const tolerance = 100 / (64 * span);
  if (time >= activate.start - tolerance && time <= activate.end + tolerance) return 'active';
  if (previous === null) return null;
  const start = bounds.activeRangeStart.text, end = bounds.activeRangeEnd.text;
  const active = timeline._metrics(start === 'auto' ? bounds.activationRangeStart.text : start,
                                  end === 'auto' ? bounds.activationRangeEnd.text : end);
  return active && (time < active.start - tolerance || time > active.end + tolerance) ? 'inactive' : previous;
}

function _applyTriggerBehavior(animation, behavior) {
  const state = animation.playState;
  switch (behavior) {
    case 'none': return;
    case 'pause':
      if (state === 'running') animation.pause();
      return;
    case 'reset':
      animation.pause();
      animation.currentTime = animation._exposeTime(animation._effectiveRate < 0 ? animation._endTime : 0);
      return;
    case 'replay':
      animation.currentTime = animation._exposeTime(animation._effectiveRate < 0 ? animation._endTime : 0);
      animation.play();
      return;
    case 'play-once':
      if (state === 'finished') return;
      break;
    case 'play-forwards':
    case 'play-backwards': {
      const rate = animation._effectiveRate;
      animation.updatePlaybackRate((behavior === 'play-backwards' ? -1 : 1) * (Math.abs(rate) || 1));
      break;
    }
  }
  animation._play(state === 'idle');
}

function _sampleTrigger(trigger) {
    const data = _triggerData.get(trigger);
    const state = _triggerRangeState(data.ranges[0], data.state);
    if (state === data.state) return;
    data.state = state;
    for (const animation of trigger.getAnimations()) _applyTriggerBehavior(animation, data.animations.get(animation)[state]);
}

class AnimationTrigger {
  constructor(token) {
    if (token !== _triggerToken) throw new TypeError('Illegal constructor');
  }
  addAnimation(animation, activateBehavior, deactivateBehavior = 'none') {
    const bound = _triggerAnimation(animation);
    const active = String(activateBehavior), inactive = String(deactivateBehavior);
    if (!_triggerBehaviors.has(active) || !_triggerBehaviors.has(inactive)) throw new TypeError('Invalid trigger behavior');
    if (bound && bound !== this) throw new DOMException('The animation already has a trigger', 'NotSupportedError');
    const data = _triggerData.get(this);
    if (animation.playState === 'idle') animation.pause();
    const previous = data.animations.get(animation), behaviors = {active, inactive};
    if (data.state && previous?.[data.state] !== behaviors[data.state])
      _applyTriggerBehavior(animation, behaviors[data.state]);
    data.animations.set(animation, behaviors);
    _triggerAnimation(animation, true, this);
    if (data.ranges.length) {
      data.realm.watchProgress(this, true);
      data.realm.scheduleUpdate();
    }
  }
  removeAnimation(animation) {
    _triggerAnimation(animation);
    const data = _triggerData.get(this);
    if (!data.animations.delete(animation)) return;
    _triggerAnimation(animation, true, null);
    if (!data.animations.size) data.realm.watchProgress(this, false);
  }
  getAnimations() { return Array.from(_triggerData.get(this).animations.keys()).sort(_compareAnimations); }
}

class TimelineTrigger extends AnimationTrigger {
  constructor(options = []) {
    super(_triggerToken);
    if (options == null || typeof options[Symbol.iterator] !== 'function') throw new TypeError('Expected a sequence of ranges');
    const list = Array.from(options, option => new TimelineTriggerRange(_triggerToken, option ?? {}));
    if (list.length > 1) throw new TypeError('Only one trigger range is supported');
    const ranges = new TimelineTriggerRangeList(_triggerToken, list);
    const timeline = list[0]?.timeline;
    const realm = timeline?._progressRealm || timeline?._animationRealm || _animationRealm;
    _triggerData.set(this, {ranges, realm, state:_triggerRangeState(list[0], null), animations:new Map()});
  }
  _sampleTimeline() { _sampleTrigger(this); }
  get ranges() { return _triggerData.get(this).ranges; }
}

for (const ctor of [AnimationTrigger, TimelineTrigger, TimelineTriggerRange, TimelineTriggerRangeList]) {
  Object.defineProperty(ctor.prototype, Symbol.toStringTag, {value:ctor.name, configurable:true});
  Object.defineProperty(globalThis, ctor.name, {value:ctor, writable:true, configurable:true});
}
