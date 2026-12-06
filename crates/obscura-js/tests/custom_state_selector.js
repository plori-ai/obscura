(() => {
  class Indicator extends HTMLElement {
    constructor() { super(); this.internals = this.attachInternals(); }
  }
  customElements.define('state-indicator', Indicator);
  const node = document.body.appendChild(document.createElement('state-indicator'));
  const sheet = document.head.appendChild(document.createElement('style'));
  sheet.textContent = 'state-indicator:state(ready) { opacity: .5 }';
  const states = node.internals.states;
  if (node.matches(':state(ready)')) return false;
  states.add('ready');
  if (document.querySelector(':state(ready)') !== node || getComputedStyle(node).opacity !== '0.5') return false;
  states.delete('ready');
  if (getComputedStyle(node).opacity !== '1') return false;
  states.add('--16px');
  if (!node.matches(':state(--16px)')) return false;
  states.clear();
  try { document.querySelector(':state(foo bar)'); } catch (e) {
    return e.name === 'SyntaxError' && !node.matches(':state(--16px)');
  }
  return false;
})()
