(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const fw = frame.contentWindow, fd = frame.contentDocument;
  class Inner extends fw.HTMLElement {}
  fw.customElements.define('frame-item', Inner);
  const adopted = document.createElement('frame-item');
  fd.adoptNode(adopted);
  if (adopted instanceof Inner) return 'upgraded by adoption alone';
  fd.body.appendChild(adopted);
  if (!(adopted instanceof Inner) || adopted.customElementRegistry !== fw.customElements) return 'adopt then insert';
  const implicit = document.createElement('frame-item');
  fd.body.appendChild(implicit);
  if (!(implicit instanceof Inner)) return 'implicit adoption';
  document.body.appendChild(implicit);
  if (!(implicit instanceof Inner) || implicit.customElementRegistry !== customElements) return 'moved back';
  const later = document.createElement('later-item');
  fd.body.appendChild(later);
  class Later extends fw.HTMLElement {}
  fw.customElements.define('later-item', Later);
  if (!(later instanceof Later)) return 'definition after insertion';
  const registry = new CustomElementRegistry();
  class Scoped extends HTMLElement {}
  registry.define('frame-item', Scoped);
  const scoped = document.createElement('frame-item', {customElementRegistry: registry});
  fd.body.appendChild(scoped);
  if (!(scoped instanceof Scoped) || scoped instanceof Inner || scoped.customElementRegistry !== registry) return 'scoped registry kept';
  const outward = fd.createElement('main-item');
  document.body.appendChild(outward);
  class Main extends HTMLElement {}
  customElements.define('main-item', Main);
  return outward instanceof Main;
})()
