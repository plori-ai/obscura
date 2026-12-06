(() => {
  const log = [];
  class Field extends HTMLElement {
    static formAssociated = true;
    constructor() { super(); this.internals = this.attachInternals(); }
    connectedCallback() { log.push('connected'); }
    formAssociatedCallback(form) { log.push(form ? form.id : 'none'); }
    formDisabledCallback(disabled) { log.push(disabled); }
    formResetCallback() { log.push('reset'); }
  }
  customElements.define('sample-field', Field);
  document.body.innerHTML = '<form id="first"><fieldset><legend></legend></fieldset></form><form id="second"></form>';
  const field = document.createElement('sample-field');
  const box = document.querySelector('fieldset');
  box.append(field);
  box.disabled = true;
  box.disabled = true;
  box.disabled = false;
  field.setAttribute('form', 'second');
  const second = document.getElementById('second');
  second.reset();
  field.remove();
  return log.join() === 'connected,first,true,false,second,reset,none' && field.internals.form === null;
})()
