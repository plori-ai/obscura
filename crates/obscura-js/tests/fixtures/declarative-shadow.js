(() => {
  const wrap = document.createElement('div');
  const markup = '<section><template shadowrootmode=open shadowrootdelegatesfocus shadowrootclonable shadowrootserializable><b>inside</b></template>outside</section>';
  wrap.innerHTML = markup;
  const inert = !wrap.firstChild.shadowRoot;
  wrap.setHTMLUnsafe(markup);
  const host = wrap.firstChild, root = host.shadowRoot;
  if (!root) return [inert, false];
  const clone = host.cloneNode(true);
  let opposite, second;
  try { host.attachShadow({mode:'closed'}); } catch (e) { opposite = e.name; }
  const hydrated = host.attachShadow({mode:'open'});
  try { host.attachShadow({mode:'open'}); } catch (e) { second = e.name; }
  return [inert, clone.shadowRoot.textContent, clone.shadowRoot.serializable,
    hydrated === root, root.delegatesFocus, root.clonable, root.childNodes.length, host.textContent, opposite, second];
})()
