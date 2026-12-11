const _viewTransitions = new WeakMap();
let _viewTransitionId = 0;
const _activeViewTransitions = new Set();
const _retiredViewTransitions = new Set();
const _queuedViewTransitions = new Set();

class ViewTransitionTypeSet extends Set {
  add(value) { return super.add(String(value)); }
  delete(value) { return super.delete(String(value)); }
  has(value) { return super.has(String(value)); }
}

class ViewTransitionAnimation extends CSSAnimation {
  constructor(instance, timing, paused, frames, easing) {
    super(instance, instance.slot, timing, 0, paused);
    this.effect._pseudo = instance.pseudo;
    this.effect._defaultKeyframeEasing = easing;
    this.effect.setKeyframes(frames);
    this._styleTiming = timing;
    this._stylePaused = paused;
    this._styleFrames = frames;
  }
  _updateStyle(timing, paused, frames, easing) {
    if (this.effect._defaultKeyframeEasing !== easing || JSON.stringify(this._styleFrames) !== JSON.stringify(frames)) {
      this.effect._defaultKeyframeEasing = easing;
      this.effect.setKeyframes(frames);
    }
    this._styleFrames = frames;
    const changes = {};
    for (const key of Object.keys(timing)) {
      if (this._styleTiming[key] !== timing[key]) changes[key] = timing[key];
    }
    if (Object.keys(changes).length) this.effect.updateTiming(changes);
    if (this._stylePaused !== paused) {
      if (paused) this.pause();
      else this.play();
    }
    this._styleTiming = timing;
    this._stylePaused = paused;
  }
  _register() { return Animation.prototype._register.call(this); }
  _native(action, value) { return Animation.prototype._native.call(this, action, value); }
}

class ViewTransition {
  constructor(root, callback, types, token) {
    if (token !== _viewTransitions) throw new TypeError('Illegal constructor');
    this._id = ++_viewTransitionId;
    this._root = root;
    this._callback = callback;
    this._types = new ViewTransitionTypeSet(types);
    this._update = Promise.withResolvers();
    this._ready = Promise.withResolvers();
    this._finished = Promise.withResolvers();
    this._waits = new Set();
    this._animations = [];
    this._watched = new WeakSet();
    this._pseudos = new Map();
    this._done = false;
    this._finishing = false;
    this._ready.promise.catch(() => {});
  }
  get transitionRoot() { return this._root; }
  get types() { return this._types; }
  get updateCallbackDone() { return this._update.promise; }
  get ready() { return this._ready.promise; }
  get finished() { return this._finished.promise; }
  waitUntil(value) {
    if (this._done) return;
    const settled = Promise.resolve(value).then(() => {}, () => {});
    this._waits.add(settled);
    settled.then(() => this._waits.delete(settled));
  }
  skipTransition() { this._skip(new DOMException('View transition skipped', 'AbortError')); }
  _skip(reason) {
    if (this._done) return;
    this._clear();
    this._ready.reject(reason);
    this.updateCallbackDone.then(() => this._finish(), reason => this._finished.reject(reason));
  }
  _clear() {
    this._done = true;
    if (_viewTransitions.get(this._root) === this) _viewTransitions.delete(this._root);
    _activeViewTransitions.delete(this);
    _retiredViewTransitions.delete(this);
    __obscuraCore.ops.op_view_snapshot_clear(_realmFrameId, this._id);
    for (const a of this._animations) {
      _waapiAnimations.delete(a);
      if (a.playState !== 'idle') a.cancel();
    }
    this._animations.length = 0;
    this._pseudos.clear();
    _domMutationEpoch++;
  }
  async _finish() {
    if (this._finishing) return;
    this._finishing = true;
    while (this._waits.size) await Promise.all(this._waits);
    if (!this._done) {
      if (_frameClock !== null && _frameClockCanRewind && this._animations.length) this._retire();
      else this._clear();
    }
    this._finished.resolve();
  }
  _retire() {
    this._done = true;
    if (_viewTransitions.get(this._root) === this) _viewTransitions.delete(this._root);
    _activeViewTransitions.delete(this);
    _retiredViewTransitions.add(this);
    this._sampleVisibility();
  }
  _sampleVisibility() {
    const visible = this._animations.some(a => a.playState !== 'finished' && a.playState !== 'idle');
    __obscuraCore.ops.op_view_snapshot_visible(_realmFrameId, this._id, visible);
  }
  _capture(next) {
    const root = this._root;
    if (!root?.isConnected) return null;
    const data = __obscuraCore.ops.op_view_snapshot(_realmFrameId, this._id, root._nid,
      root === root.ownerDocument.documentElement, next);
    return data == null ? null : new Map(JSON.parse(data));
  }
  _frames(instance, geometry, easing) {
    const definitions = JSON.parse(__obscuraCore.ops.op_css_keyframe_declarations(_realmFrameId, instance.name));
    if (definitions.length) return _cssKeyframes(definitions, easing);
    const from = geometry.before, to = geometry.after;
    const rect = ([x,y,width,height]) => ({transform:'translate(' + x + 'px, ' + y + 'px)', width:width+'px', height:height+'px'});
    let frames;
    if (instance.name === '-ua-view-transition-group-anim-' + geometry.name && from && to)
      frames = [{offset:0, ...rect(from)}];
    else if (instance.name === '-ua-view-transition-fade-in') frames = [{offset:0, opacity:0}];
    else if (instance.name === '-ua-view-transition-fade-out') frames = [{offset:1, opacity:0}];
    else if (instance.name === '-ua-mix-blend-mode-plus-lighter') frames = [{mixBlendMode:'plus-lighter'}, {mixBlendMode:'plus-lighter'}];
    return frames?.map(frame => ({...frame, easing}));
  }
  _refresh() {
    if (this._done || this._styleEpoch === _domMutationEpoch || this._refreshing) return;
    this._refreshing = true;
    try {
      const rows = new Map(JSON.parse(__obscuraCore.ops.op_view_animations(_realmFrameId, this._root._nid) || '[]'));
      const updated = [];
      for (const [pseudo, group] of this._pseudos) {
        const pending = group.animations.slice();
        const next = [];
        const entries = rows.get(pseudo) || [];
        for (const [name, slot, duration, delay, iterations, direction, fill, easing, paused] of entries.reverse()) {
          const instance = {name, slot, target:this._root, pseudo, delay};
          const frames = this._frames(instance, group, easing);
          if (!frames) continue;
          const timing = {duration, delay, iterations:iterations ?? Infinity, direction, fill, easing:'linear'};
          const index = pending.findLastIndex(animation => animation.animationName === name);
          let animation;
          if (index >= 0) {
            animation = pending.splice(index, 1)[0];
            animation._instance.slot = slot;
            animation._instance.delay = delay;
            animation._updateStyle(timing, paused, frames, easing);
          } else {
            instance.animation = animation = new ViewTransitionAnimation(instance, timing, paused, frames, easing);
            _cssAnimationEvent(instance, 'animationstart', Math.max(0, -delay));
            animation.finished.then(() => _cssAnimationEvent(instance, 'animationend', animation.effect.getComputedTiming().activeDuration),
              () => _cssAnimationEvent(instance, 'animationcancel', animation.currentTime ?? 0));
          }
          next.unshift(animation);
        }
        group.animations = next;
        updated.push(...next);
        for (const animation of pending) {
          animation.cancel();
          _waapiAnimations.delete(animation);
        }
      }
      this._animations = updated;
      this._styleEpoch = _domMutationEpoch;
    } finally { this._refreshing = false; }
  }
  _checkFinished() {
    if (this._done) return;
    this._refresh();
    let active = false;
    for (const animation of _waapiAnimations) {
      if (animation.effect?.target !== this._root || !this._pseudos.has(animation.effect.pseudoElement)) continue;
      if (animation.playState === 'finished' || animation.playState === 'idle') continue;
      active = true;
      if (this._watched.has(animation.finished)) continue;
      this._watched.add(animation.finished);
      animation.finished.then(() => this._checkFinished(), () => this._checkFinished());
    }
    if (!active) this._finish();
  }
  _activate(old, fresh) {
    this._pseudos.set('::view-transition', {animations:[]});
    for (const name of new Set([...old.keys(), ...fresh.keys()])) {
      const before = old.get(name), after = fresh.get(name);
      for (const role of ['group', 'image-pair', ...(before ? ['old'] : []), ...(after ? ['new'] : [])]) {
        const pseudo = '::view-transition-' + role + '(' + CSS.escape(name) + ')';
        this._pseudos.set(pseudo, {name, before, after, animations:[]});
      }
    }
    _activeViewTransitions.add(this);
    _watchCssAnimations();
    this._refresh();
    this._ready.resolve();
    queueMicrotask(() => this._checkFinished());
  }
  async _run() {
    let old = null;
    if (!this._done) {
      old = this._capture(false);
      if (!old) this._skip(new DOMException('Could not capture the old view', 'InvalidStateError'));
    }
    try {
      if (this._callback) await Reflect.apply(this._callback, undefined, []);
    } catch (error) {
      this._update.reject(error);
      this._skip(error);
      return;
    }
    this._update.resolve();
    if (this._done) return;
    const fresh = this._capture(true);
    if (fresh) this._activate(old, fresh);
    else this._skip(new DOMException('Could not capture the new view', 'InvalidStateError'));
  }
}

class PageRevealEvent extends Event {
  constructor(type, init = {}) {
    super(type, init);
    if (init.viewTransition != null && !(init.viewTransition instanceof ViewTransition)) throw new TypeError('Invalid view transition');
    this._transition = init.viewTransition ?? null;
  }
  get viewTransition() { return this._transition; }
}
class PageSwapEvent extends Event {
  constructor(type, init = {}) {
    super(type, init);
    if (init.viewTransition != null && !(init.viewTransition instanceof ViewTransition)) throw new TypeError('Invalid view transition');
    this._transition = init.viewTransition ?? null;
    this._activation = init.activation ?? null;
  }
  get viewTransition() { return this._transition; }
  get activation() { return this._activation; }
}

function _startViewTransition(input) {
  const doc = this.nodeType === 9 ? this : this.ownerDocument;
  const root = this.nodeType === 9 ? this.documentElement : this;
  const callback = typeof input === 'function' ? input : input?.update;
  if (callback != null && typeof callback !== 'function') throw new TypeError('Expected an update callback');
  const vt = new ViewTransition(root, callback, input?.types, _viewTransitions);
  if (root) {
    _viewTransitions.get(root)?.skipTransition();
    _viewTransitions.set(root, vt);
  }
  if (!root || doc._iframeEl?.isConnected === false || doc.defaultView?.frameElement?.isConnected === false) vt.skipTransition();
  const run = () => {
    if (!_queuedViewTransitions.delete(vt)) return;
    if (vt._startTimer !== undefined) _cancelScheduled(vt._startTimer);
    vt._run().catch(error => { vt._update.reject(error); vt._skip(error); });
  };
  vt._start = run;
  _queuedViewTransitions.add(vt);
  if (_frameClock === null && !vt._done) vt._startTimer = _scheduleAfter(0, run);
  else queueMicrotask(run);
  return vt;
}

function _viewTransitionHits(doc, hits) {
  if (doc !== globalThis.document) return hits;
  const captured = __obscuraCore.ops.op_view_captured_elements(_realmFrameId);
  if (!captured) return hits;
  const nodes = new Set(captured.map(id => _wrapEl(id)));
  const live = hits.filter(element => {
    for (let node = element; node; node = node.parentElement) if (nodes.has(node)) return false;
    return true;
  });
  return [doc.documentElement, ...live];
}

function _startQueuedViewTransitions() {
  for (const vt of Array.from(_queuedViewTransitions)) vt._start();
  __obscuraCore.runMicrotasks();
}

const _cssWideKeywords = new Set(['initial', 'inherit', 'unset', 'revert', 'revert-layer', 'default']);
const _noViewTransitionTypes = Object.freeze([]);

class CSSViewTransitionRule extends CSSRule {
  #navigation;
  #types;
  constructor(navigation, types) {
    super('', 0);
    this.#navigation = navigation;
    this.#types = types && Object.freeze(types);
  }
  get navigation() { return this.#navigation; }
  get types() { return this.#types ?? _noViewTransitionTypes; }
  get cssText() {
    const descriptors = [];
    if (this.#navigation) descriptors.push('navigation: ' + this.#navigation + ';');
    if (this.#types) descriptors.push('types: ' + (this.#types.length ? this.#types.join(' ') : 'none') + ';');
    return '@view-transition { ' + descriptors.map(text => text + ' ').join('') + '}';
  }
}
Object.defineProperty(CSSViewTransitionRule.prototype, Symbol.toStringTag, { value: 'CSSViewTransitionRule', configurable: true });

function _viewTransitionRule(text) {
  const open = text.indexOf('{');
  if (open < 0 || !text.endsWith('}') || text.slice(0, open).trim()) return null;
  let navigation = '', types = null;
  for (const declaration of _splitCssDeclarations(text.slice(open + 1, -1))) {
    const colon = declaration.indexOf(':');
    if (colon < 0) continue;
    const name = declaration.slice(0, colon).trim().toLowerCase();
    const value = declaration.slice(colon + 1).trim();
    if (/!\s*important\s*$/i.test(value)) continue;
    const words = value.split(/\s+/).filter(Boolean);
    if (name === 'navigation' && words.length === 1 && /^(auto|none)$/i.test(words[0])) {
      navigation = words[0].toLowerCase();
    } else if (name === 'types' && words.length) {
      if (words.length === 1 && words[0].toLowerCase() === 'none') types = [];
      else if (words.every(word => /^-?(?:[A-Za-z_\u0080-\uffff]|\\.)(?:[\w\-\u0080-\uffff]|\\.)*$/.test(word)
          && !_cssWideKeywords.has(word.toLowerCase()) && word.toLowerCase() !== 'none'
          && !word.toLowerCase().startsWith('-ua-'))) types = words;
    }
  }
  return new CSSViewTransitionRule(navigation, types);
}

function _installViewTransitions() {
  globalThis.CSSViewTransitionRule = CSSViewTransitionRule;
  _webIdlGlobal('CSSViewTransitionRule');
  if (typeof __obscuraCore.ops.op_view_snapshot !== 'function') return;
  globalThis.PageSwapEvent = PageSwapEvent;
  globalThis.PageRevealEvent = PageRevealEvent;
  globalThis.ViewTransition = ViewTransition;
  globalThis.ViewTransitionTypeSet = ViewTransitionTypeSet;
  for (const proto of [Document.prototype, _IframeDocument.prototype, Element.prototype]) {
    Object.defineProperty(proto, 'startViewTransition', {configurable:true, writable:true, value:_startViewTransition});
    Object.defineProperty(proto, 'activeViewTransition', Object.getOwnPropertyDescriptor({get activeViewTransition() {
      return _viewTransitions.get(this.nodeType === 9 ? this.documentElement : this) ?? null;
    }}, 'activeViewTransition'));
    _webIdlMember(proto, 'startViewTransition');
    _webIdlMember(proto, 'activeViewTransition');
  }
  for (const name of ['PageSwapEvent', 'PageRevealEvent', 'ViewTransition', 'ViewTransitionTypeSet']) _webIdlGlobal(name);
}
