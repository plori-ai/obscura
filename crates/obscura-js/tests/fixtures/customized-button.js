(() => {
  let constructed = 0;
  class Button extends HTMLButtonElement {
    constructor() { super(); constructed++; }
  }
  customElements.define('choice-button', Button, {extends:'button'});
  const directly = new Button();
  const created = document.createElement('button', {is:'choice-button'});
  const container = document.createElement('div');
  container.innerHTML = '<button is="choice-button">Choose</button>';
  const parsed = container.firstChild;
  const clone = created.cloneNode(true);
  const ordinary = document.createElement('button');
  ordinary.setAttribute('is', 'choice-button');
  container.appendChild(ordinary);
  customElements.upgrade(container);
  return [directly.localName, directly.ownerDocument === document,
    created instanceof Button, parsed instanceof Button, clone instanceof Button,
    created.getAttribute('is'), created.outerHTML, ordinary instanceof Button, constructed];
})()
