(() => {
  const log = [];
  document.body.innerHTML = '<form id="owner"><fieldset disabled><late-field></late-field></fieldset></form><late-field></late-field>';
  customElements.define('late-field', class extends HTMLElement {
    static formAssociated = true;
    connectedCallback() { log.push('connected'); }
    formAssociatedCallback(form) { log.push(form ? form.id : 'none'); }
    formDisabledCallback(disabled) { log.push(disabled); }
  });
  return log.join() === 'connected,owner,true,connected';
})()
