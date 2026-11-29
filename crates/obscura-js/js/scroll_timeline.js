const _progressTimelines = new WeakMap();
const _viewTimelineToken = Symbol();

function _progressTimelineTarget(options, view) {
  const axis = String(options?.axis ?? 'block');
  if (!['block','inline','x','y'].includes(axis)) throw new TypeError('Invalid scroll axis');
  const target = view ? options?.subject ?? null :
    options?.source === undefined ? document.scrollingElement : options.source;
  if (target !== null && !_animationTargetRealm(target)) throw new TypeError('Expected an Element');
  let insets = ['auto','auto'];
  if (view) {
    const value = options?.inset ?? 'auto';
    let parts;
    if (typeof value !== 'string' && value != null && typeof value[Symbol.iterator] === 'function') {
      parts = Array.from(value, item => {
        if (item instanceof CSSKeywordValue && item.value === 'auto' || item instanceof CSSNumericValue) return String(item);
        throw new TypeError('Invalid view timeline inset');
      });
    } else {
      parts = _cssSplitWhitespace(String(value));
    }
    if (!parts || parts.length < 1 || parts.length > 2) throw new TypeError('Invalid view timeline inset');
    insets = parts.map(word => {
      if (word.toLowerCase() === 'auto') return 'auto';
      if (!__obscuraCore.ops.op_animation_range?.('animation-range-start',word,'animation-range-start')
          || /^(normal|cover|contain|entry|exit|scroll)(?:\s|-|$)/i.test(word)) throw new TypeError('Invalid view timeline inset');
      return word;
    });
    if (insets.length === 1) insets.push(insets[0]);
  }
  return {target, axis, insets, view};
}

function _progressSource(timeline, start, end) {
  const binding = _progressTimelines.get(timeline);
  const target = binding.target;
  const realm = target ? _animationTargetRealm(target) : _animationRealm;
  const root = target?.ownerDocument?.scrollingElement;
  return {frame:realm.frame, target:target?._nid ?? 0, root:root?._nid ?? 0, view:binding.view, axis:binding.axis,
    insets:binding.insets, rangeStart:start || 'normal', rangeEnd:end || 'normal'};
}

function _progressMetrics(timeline, start, end) {
  const source = _progressSource(timeline, start, end);
  return source.target && source.root ? __obscuraCore.ops.op_scroll_timeline_metrics?.(source.frame, source.target, source.root,
    source.view, source.axis, ...source.insets, source.rangeStart, source.rangeEnd) : null;
}

class ScrollTimeline extends AnimationTimeline {
  get _progressRealm() { return _animationTargetRealm(_progressTimelines.get(this).target) || _animationRealm; }
  _source(start, end) { return _progressSource(this, start, end); }
  _metrics(start, end) { return _progressMetrics(this, start, end); }
  constructor(options = {}, token) {
    super(_animationTimelineToken);
    _progressTimelines.set(this, _progressTimelineTarget(options, token === _viewTimelineToken));
  }
  get source() {
    const binding = _progressTimelines.get(this);
    if (!binding.view) return binding.target;
    const metrics = _progressMetrics(this);
    return metrics ? _animationTargetRealm(binding.target).element(metrics.source) : null;
  }
  get axis() { return _progressTimelines.get(this).axis; }
  get duration() { return CSS.percent(100); }
  get currentTime() {
    const value = _progressMetrics(this)?.progress;
    return value == null ? null : CSS.percent(value);
  }
}

class ViewTimeline extends ScrollTimeline {
  constructor(options = {}) { super(options, _viewTimelineToken); }
  get subject() { return _progressTimelines.get(this).target; }
  getCurrentTime(name = 'cover') {
    name = String(name);
    if (!_rangeNames.has(name) && name !== 'scroll') return null;
    const metrics = _progressMetrics(this, name + ' 0%', name + ' 100%');
    if (metrics?.progress == null || metrics.start === metrics.end) return null;
    return CSS.percent((metrics.progress - metrics.start) * 100 / (metrics.end - metrics.start));
  }
  get startOffset() {
    const range = _progressMetrics(this);
    return range?.progress == null ? null : CSS.px(range.cover[0]);
  }
  get endOffset() {
    const range = _progressMetrics(this);
    return range?.progress == null ? null : CSS.px(range.cover[1]);
  }
}

Object.defineProperties(globalThis, {
  ScrollTimeline: {value:ScrollTimeline, configurable:true, writable:true},
  ViewTimeline: {value:ViewTimeline, configurable:true, writable:true},
});
