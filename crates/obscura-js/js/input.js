// Shared by the pipe and CDP input adapters. State belongs to this document.
(() => {
  let hovered = null;
  let down = null;
  let held = 0;
  let moved = false;

  function dispatch(target, event) {
    return _host.__obscura_dispatchDomEvent(target, _host.__obscura_markTrusted(event));
  }

  const active = Function.prototype.call.bind(
    Object.getOwnPropertyDescriptor(Document.prototype, 'activeElement').get);
  const queryAll = Function.prototype.call.bind(Document.prototype.querySelectorAll);

  function advanceFocus(backward) {
    const candidates = queryAll(document,
      'a[href],area[href],button,input,select,textarea,iframe,[tabindex],[contenteditable]'
    );
    const stops = [];
    const hidden = new Map();
    function excluded(el) {
      if (!el) return false;
      if (!hidden.has(el)) {
        hidden.set(el, el.hasAttribute('inert') || el.hasAttribute('hidden') ||
          getComputedStyle(el).display === 'none' || excluded(el.parentElement));
      }
      return hidden.get(el);
    }
    for (const el of candidates) {
      const index = !el.hasAttribute('tabindex') && el.isContentEditable ? 0 : el.tabIndex;
      if (index < 0 || _host.__obscura_isDisabled(el) ||
          (el.localName === 'input' && _host.__obscura_inputType(el) === 'hidden') ||
          excluded(el) || ['hidden', 'collapse'].includes(getComputedStyle(el).visibility)) continue;
      stops.push({el, index});
    }
    // Stable sort preserves tree order within a tabindex. Zero follows all positives.
    stops.sort((a, b) => (a.index || Infinity) - (b.index || Infinity));
    if (backward) stops.reverse();
    const focused = active(document);
    const current = stops.findIndex(stop => stop.el === focused);
    if (stops.length) stops[(current + 1) % stops.length].el.focus();
  }

  function keyboard(event, modifiers) {
    const up = event.type === 'keyUp';
    const target = active(document) || document.body;
    const tab = event.key === 'Tab' || event.code === 'Tab' || event.windowsVirtualKeyCode === 9;
    const key = tab ? 'Tab' : event.key ?? '';
    const keyCode = tab ? 9 : event.windowsVirtualKeyCode ?? 0;
    const allowed = dispatch(target, new KeyboardEvent(up ? 'keyup' : 'keydown', {
      ...modifiers, bubbles: true, cancelable: true, composed: true, key,
      code: tab ? 'Tab' : event.code ?? '', keyCode, which: keyCode, repeat: !!event.autoRepeat
    }));
    _host.__obscura_keyCanceled = !up && !allowed;
    if (!allowed) {
      if (up) _host.__obscura_spaceActivation = null;
      return;
    }
    if (tab) {
      if (!up && !modifiers.altKey && !modifiers.ctrlKey && !modifiers.metaKey) {
        advanceFocus(modifiers.shiftKey);
      }
    } else {
      _host.__obscura_keyDefault(target, key, up ? 'up' : 'down');
    }
  }

  function path(node) {
    const nodes = [];
    for (; node; node = node.parentElement) nodes.push(node);
    return nodes;
  }

  function transition(target, init) {
    if (target === hovered) return;
    const old = hovered?.isConnected ? hovered : null;
    hovered = target;
    _host.__obscura_setHovered(target);
    const exited = path(old);
    const entered = path(target);
    while (exited.length && exited.at(-1) === entered.at(-1)) {
      exited.pop();
      entered.pop();
    }
    entered.reverse();
    for (const pointer of [true, false]) {
      function boundary(node, type, relatedTarget, bubbles) {
        const options = {...init, relatedTarget, bubbles, composed: bubbles, cancelable: bubbles};
        dispatch(node, pointer ? new PointerEvent('pointer' + type, {...options, button: -1})
                               : new MouseEvent('mouse' + type, {...options, button: 0}));
      }
      if (old) boundary(old, 'out', target, true);
      for (const node of exited) boundary(node, 'leave', target, false);
      if (target) boundary(target, 'over', old, true);
      for (const node of entered) boundary(node, 'enter', old, false);
    }
  }

  _host.cancelPress = () => { down = null; };

  // `through` marks the owner of the frame that receives the event itself.
  _host.input = function(event, target, through = false) {
    const {type, x = 0, y = 0, modifiers = 0, clickCount = 1} = event;
    const flags = {altKey: !!(modifiers & 1), ctrlKey: !!(modifiers & 2),
                   metaKey: !!(modifiers & 4), shiftKey: !!(modifiers & 8)};
    if (type === 'keyDown' || type === 'rawKeyDown' || type === 'keyUp') {
      keyboard(event, flags);
      return;
    }
    const move = type === 'mouseMoved';
    const press = type === 'mousePressed';
    if (!move && !press && type !== 'mouseReleased') return;
    if (arguments.length < 2) target = document.elementFromPoint(x, y);
    target = target || (move ? null : _host.__obscura_click_target || active(document) || document.body);
    const button = Math.max(0, ['left', 'middle', 'right', 'back', 'forward'].indexOf(event.button));
    const mask = event.button === 'none' ? 0 : [1, 4, 2, 8, 16][button];
    const buttons = event.buttons ?? (move ? held : press ? held | mask : held & ~mask);
    const init = {...flags, bubbles: true, cancelable: true, composed: true, view: globalThis,
                  clientX: x, clientY: y, button, buttons, detail: 0, pointerId: 1,
                  pointerType: 'mouse', isPrimary: true, pressure: buttons ? 0.5 : 0};
    if (through && !moved && target === hovered) hovered = null;
    moved ||= move;
    if (move || press) transition(target, init);
    held = buttons;
    if (!target || through) return;
    if (move) {
      dispatch(target, new PointerEvent('pointermove', {...init, button: -1}));
      dispatch(target, new MouseEvent('mousemove', {...init, button: 0}));
      return;
    }
    if (press) {
      down = {target, button};
      _host.__obscura_click_target = target;
      dispatch(target, new PointerEvent('pointerdown', init));
      if (dispatch(target, new MouseEvent('mousedown', {...init, detail: clickCount}))) {
        const focusTarget = _host.__obscura_interactiveHost(target) || target.closest('[tabindex]');
        if (focusTarget && !_host.__obscura_isDisabled(focusTarget)) focusTarget.focus();
        else if (active(document) && active(document) !== document.body) active(document).blur();
      }
      return;
    }
    const pressed = down;
    down = null;
    dispatch(target, new PointerEvent('pointerup', init));
    dispatch(target, new MouseEvent('mouseup', {...init, detail: clickCount}));
    if (pressed && pressed.button === button && button === 0) activate(pressed.target, target, init, clickCount);
  };

  function activate(clickTarget, target, init, clickCount) {
    while (clickTarget && !clickTarget.contains(target)) clickTarget = clickTarget.parentElement;
    if (!clickTarget || _host.__obscura_isDisabled(clickTarget)) return;
    // Use the same pre-activation and cancellation path as Element.click().
    const click = _host.__obscura_markTrusted(new MouseEvent('click', {...init, detail: clickCount}));
    if (!_domEventDispatch(clickTarget, click, false, true)) return;
    if (clickCount === 2) {
      dispatch(clickTarget, new MouseEvent('dblclick', {...init, detail: 2}));
    } else if (clickCount >= 3 && ['input', 'textarea'].includes(clickTarget.localName)) {
      clickTarget.setSelectionRange(0, clickTarget.value.length);
    }
  }
})();
