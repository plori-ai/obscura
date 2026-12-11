(() => {
  class Picker extends HTMLElement {
    static formAssociated = true;
    constructor() { super(); this.internals = this.attachInternals(); }
  }
  customElements.define('sample-picker', Picker);
  class Plain extends HTMLElement {
    constructor() { super(); this.internals = this.attachInternals(); }
  }
  customElements.define('sample-plain', Plain);
  const plain = document.createElement('sample-plain');
  for (const read of [() => plain.internals.form, () => plain.internals.validity, () => plain.internals.setValidity({})]) {
    try { read(); return 'plain element is not form-associated'; } catch (e) { if (e.name !== 'NotSupportedError') throw e; }
  }
  const form = document.body.appendChild(document.createElement('form'));
  const picker = form.appendChild(document.createElement('sample-picker'));
  const {internals} = picker;
  if (internals.form !== form || !Array.from(form.elements).includes(picker) || !internals.willValidate) return 'owner';
  const validity = internals.validity;
  if (!(validity instanceof ValidityState) || validity !== internals.validity || !validity.valid) return 'validity object';
  try { internals.setValidity({valueMissing: true}); return 'message required'; } catch (e) { if (!(e instanceof TypeError)) throw e; }
  internals.setValidity({valueMissing: true}, 'choose one', picker);
  try { internals.setValidity({valueMissing: true}, 'choose one', document.body); return 'anchor outside'; } catch (e) { if (e.name !== 'NotFoundError') throw e; }
  internals.setValidity({valueMissing: true}, 'choose one');
  if (validity.valid || !validity.valueMissing || internals.validationMessage !== 'choose one') return 'flags';
  let invalid = 0;
  picker.addEventListener('invalid', () => invalid++);
  if (form.checkValidity() || internals.checkValidity() || invalid !== 2) return 'form validation';
  picker.setAttribute('readonly', '');
  if (internals.willValidate || !form.checkValidity()) return 'readonly bars validation';
  picker.removeAttribute('readonly');
  internals.setValidity({});
  return validity.valid && internals.validationMessage === '' && form.checkValidity();
})()
