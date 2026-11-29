(() => {
  const registry = new CustomElementRegistry();
  const name = 'scoped-item';
  const global = document.body.appendChild(document.createElement(name));
  const scoped = document.body.appendChild(document.createElement(name, {customElementRegistry:registry}));
  class Local extends HTMLElement {}
  class Global extends HTMLElement {}
  registry.define(name, Local);
  if (!(scoped instanceof Local) || global instanceof Local) return false;
  customElements.define(name, Global);
  const late = document.createElement(name, {customElementRegistry:registry});
  return global instanceof Global && late instanceof Local && scoped instanceof Local;
})()
