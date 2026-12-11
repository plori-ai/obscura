(function installFormValidation() {
  const owners = new WeakMap();
  const textTypes = new Set(['text', 'search', 'tel', 'url', 'email', 'password']);
  const readonlyTypes = new Set([...textTypes, 'date', 'time', 'month', 'week', 'datetime-local', 'number']);
  const email = /^[a-zA-Z0-9.!#$%&'*+\/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$/;

  function candidate(el) {
    if (_isActuallyDisabled(el) || el.closest('datalist')) return false;
    if (_isFormAssociatedCustomElement(el)) return !el.hasAttribute('readonly');
    switch (el.localName) {
      case 'textarea': return !el.readOnly;
      case 'select': return true;
      case 'button': return el.type === 'submit';
      case 'input': return !['hidden', 'reset', 'button'].includes(el.type)
        && !(el.readOnly && readonlyTypes.has(el.type));
      default: return false;
    }
  }

  function missing(el, type) {
    if (type === 'radio') {
      if (!el.name) return false;
      const group = [el];
      for (const input of el.getRootNode().querySelectorAll('input')) {
        if (input !== el && input.type === type && input.name === el.name && input.form === el.form) group.push(input);
      }
      return group.some(input => input.required) && !group.some(input => input.checked);
    }
    if (!el.required) return false;
    if (el.localName === 'select') {
      const options = _selectOptions(el);
      const index = el.selectedIndex;
      if (index < 0) return true;
      return index === 0 && !el.multiple && el.size <= 1 && options[0].parentElement === el && !options[0].value;
    }
    const mutable = !_isActuallyDisabled(el) && !el.readOnly;
    if (el.localName === 'textarea') return mutable && !el.value;
    if (type === 'checkbox') return !el.checked;
    if (type === 'file') return !el.files?.length;
    return readonlyTypes.has(type) && mutable && !el.value;
  }

  function mismatch(el) {
    if (!el.value) return false;
    if (el.type === 'url') {
      try { new URL(el.value); return false; } catch { return true; }
    }
    if (el.type !== 'email') return false;
    return (el.multiple ? el.value.split(',') : [el.value]).some(value => !email.test(value.trim()));
  }

  function patternMismatch(el) {
    if (!textTypes.has(el.type) || !el.value || !el.hasAttribute('pattern')) return false;
    try {
      const pattern = new RegExp('^(?:' + el.pattern + ')$', 'v');
      return (el.type === 'email' && el.multiple ? el.value.split(',').map(v => v.trim()) : [el.value])
        .some(value => !pattern.test(value));
    } catch { return false; }
  }

  function outsideRange(el, above) {
    const type = el.type;
    if (!(type in _INPUT_NUM_TYPES)) return false;
    const value = el.valueAsNumber;
    const min = _inputParseNumber(type, el.min);
    const max = _inputParseNumber(type, el.max);
    if (type === 'time' && max < min) return value > max && value < min;
    return above ? value > max : value < min;
  }

  function stepMismatch(el) {
    const type = el.type;
    if (!(type in _INPUT_NUM_TYPES) || el.step.toLowerCase() === 'any') return false;
    const value = el.valueAsNumber;
    if (!Number.isFinite(value)) return false;
    const step = +el.step;
    const interval = (step > 0 && Number.isFinite(step) ? step : _INPUT_STEP_DEFAULT[type]) * _INPUT_STEP_SCALE[type];
    let base = _inputParseNumber(type, el.min);
    if (!Number.isFinite(base)) base = _inputParseNumber(type, el.getAttribute('value'));
    if (!Number.isFinite(base)) base = type === 'week' ? -259200000 : 0;
    const count = (value - base) / interval;
    return Math.abs(count - Math.round(count)) > Math.min(1e-7, Number.EPSILON * Math.max(1, Math.abs(count)) * 4);
  }

  // https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#limiting-user-input-length:-the-maxlength-attribute
  function hasLengthLimits(el) {
    return el.localName === 'textarea' || (el.localName === 'input' && textTypes.has(el.type));
  }
  function tooLong(el) {
    if (!el._userEdit || !hasLengthLimits(el)) return false;
    const limit = el.maxLength;
    return limit >= 0 && el.value.length > limit;
  }
  function tooShort(el) {
    if (!el._userEdit || !hasLengthLimits(el)) return false;
    const limit = el.minLength;
    const length = el.value.length;
    return limit >= 0 && length > 0 && length < limit;
  }

  const flags = {
    badInput: el => el.localName === 'input' && !!el._userEdit?.badInput && _BAD_INPUT_TYPES.has(el.type),
    customError: el => !!el._customValidityMessage,
    patternMismatch, rangeOverflow: el => outsideRange(el, true), rangeUnderflow: el => outsideRange(el, false),
    stepMismatch, tooLong, tooShort, typeMismatch: mismatch,
    valueMissing: el => missing(el, el.type),
  };
  for (const [name, evaluate] of Object.entries(flags)) {
    flags[name] = el => _isFormAssociatedCustomElement(el) ? !!el._internalsValidity?.[name] : evaluate(el);
  }
  const ValidityState = class ValidityState {
    constructor() { throw new TypeError('Illegal constructor'); }
  };
  globalThis.ValidityState = ValidityState;
  for (const [name, evaluate] of Object.entries(flags)) {
    Object.defineProperty(ValidityState.prototype, name, Object.getOwnPropertyDescriptor({
      get [name]() { return evaluate(owners.get(this)); },
    }, name));
  }
  Object.defineProperty(ValidityState.prototype, 'valid', Object.getOwnPropertyDescriptor({
    get valid() { return !Object.keys(flags).some(key => this[key]); },
  }, 'valid'));

  function satisfiesConstraints(control) {
    return !candidate(control) || !Object.values(flags).some(evaluate => evaluate(control));
  }
  // https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#statically-validate-the-constraints
  function unhandledInvalidControls(controls) {
    const invalid = controls.filter(control => !satisfiesConstraints(control));
    return {invalid, unhandled: invalid.filter(control => control.dispatchEvent(new Event('invalid', {cancelable: true})))};
  }
  // Chrome reports a problem by focusing the first focusable control whose invalid event was not canceled.
  function reportProblem(unhandled) {
    for (const control of unhandled) {
      HTMLElement.prototype.focus.call(control);
      if (control.getRootNode().activeElement === control) return;
    }
  }
  function validationMessage(el) {
    if (!candidate(el)) return '';
    if (_isFormAssociatedCustomElement(el)) return el._internalsMessage || '';
    return el._customValidityMessage || (satisfiesConstraints(el) ? '' : 'Please enter a valid value.');
  }
  function validityState(el) {
    if (!el._validityState) {
      const state = Object.create(ValidityState.prototype);
      owners.set(state, el);
      el._validityState = state;
    }
    return el._validityState;
  }
  function checkValidity(el) { return unhandledInvalidControls([el]).invalid.length === 0; }
  function reportValidity(el) {
    const {invalid, unhandled} = unhandledInvalidControls([el]);
    reportProblem(unhandled);
    return invalid.length === 0;
  }
  function formControls(form) {
    return Array.from(_formControls(form));
  }
  const members = {
    get validity() { return validityState(this); },
    get willValidate() { return candidate(this); },
    get validationMessage() { return validationMessage(this); },
    setCustomValidity(message) {
      if (arguments.length < 1) throw new TypeError('A validation message is required');
      this._customValidityMessage = `${message}`;
    },
    checkValidity() { return checkValidity(this); },
    reportValidity() { return reportValidity(this); },
  };
  const internalsMembers = {
    get validity() { return validityState(this._target()); },
    get willValidate() { return candidate(this._target()); },
    get validationMessage() { return validationMessage(this._target()); },
    checkValidity() { return checkValidity(this._target()); },
    reportValidity() { return reportValidity(this._target()); },
  };
  Object.defineProperties(ElementInternals.prototype, Object.getOwnPropertyDescriptors(internalsMembers));
  for (const iface of [HTMLButtonElement, HTMLInputElement, HTMLSelectElement, HTMLTextAreaElement,
      HTMLFieldSetElement, HTMLOutputElement, HTMLObjectElement]) {
    Object.defineProperties(iface.prototype, Object.getOwnPropertyDescriptors(members));
  }
  const formMembers = {
    checkValidity() { return unhandledInvalidControls(formControls(this)).invalid.length === 0; },
    reportValidity() {
      const {invalid, unhandled} = unhandledInvalidControls(formControls(this));
      reportProblem(unhandled);
      return invalid.length === 0;
    },
  };
  for (const [name, value] of Object.entries(formMembers)) {
    Object.defineProperty(HTMLFormElement.prototype, name, {
      value, configurable: true, writable: true, enumerable: true,
    });
  }
})();
