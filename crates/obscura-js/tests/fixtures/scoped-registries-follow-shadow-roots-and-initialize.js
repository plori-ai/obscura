(() => {
  const registry = new CustomElementRegistry();
  class Local extends HTMLElement {}
  class Global extends HTMLElement {}
  registry.define('shared-name', Local);
  customElements.define('shared-name', Global);
  const host = document.body.appendChild(document.createElement('div'));
  const root = host.attachShadow({mode: 'open', customElementRegistry: registry});
  root.innerHTML = '<shared-name></shared-name>';
  if (!(root.firstChild instanceof Local) || root.customElementRegistry !== registry) return 'shadow root registry';
  const moved = root.appendChild(document.createElement('shared-name'));
  if (!(moved instanceof Global) || moved.customElementRegistry !== customElements) return 'creation registry is kept';
  if (new Local().customElementRegistry !== registry || new Global().customElementRegistry !== customElements) return 'direct construction';
  if (document.body.attachShadow === undefined || document.customElementRegistry !== customElements) return 'document registry';
  const unassigned = document.createElement('shared-name', {customElementRegistry: null});
  if (unassigned.customElementRegistry !== null || unassigned instanceof Global) return 'null registry';
  registry.initialize(unassigned);
  document.body.appendChild(unassigned);
  if (unassigned.customElementRegistry !== registry || !(unassigned instanceof Local)) return 'initialize';
  try { document.createElement('shared-name', {customElementRegistry: registry, is: 'x-y'}); return 'is with registry'; }
  catch (e) { if (e.name !== 'NotSupportedError') throw e; }
  return true;
})()
