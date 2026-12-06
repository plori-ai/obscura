(() => {
  const seen = [], host = document.createElement('div');
  const shadow = host.attachShadow({mode:'closed'});
  class Probe extends HTMLElement {
    connectedCallback() { seen.push('original'); }
  }
  customElements.define('probe-callback', Probe);
  Probe.prototype.connectedCallback = () => seen.push('changed');
  shadow.appendChild(document.createElement('probe-callback'));
  document.body.appendChild(host);
  class Invalid extends HTMLElement {
    constructor() { super(); this.id = 'added'; }
  }
  customElements.define('probe-invalid', Invalid);
  let error;
  window.onerror = (_message, _url, _line, _column, value) => { error = value; return true; };
  const invalid = document.createElement('probe-invalid');
  window.onerror = null;
  return [seen, error?.name, invalid.localName, invalid instanceof Invalid, invalid.id];
})()
