(() => {
  const registry = new CustomElementRegistry();
  class Local extends HTMLElement {}
  registry.define('cloned-item', Local);
  const original = document.createElement('cloned-item', {customElementRegistry: registry});
  const copy = original.cloneNode();
  document.body.appendChild(copy);
  return copy.customElementRegistry === registry && copy instanceof Local
    && document.createElement('div').cloneNode().customElementRegistry === customElements;
})()
