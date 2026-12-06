(() => {
  document.body.innerHTML = '<null></null><undefined></undefined>';
  const fragment = document.createDocumentFragment();
  fragment.append(document.createElement('null'));
  for (const root of [document, document.body, fragment]) {
    if (root.querySelector(null)?.localName !== 'null' || root.querySelectorAll(null).length !== 1) return 'null';
    if (root !== fragment && root.querySelector(undefined)?.localName !== 'undefined') return 'undefined';
    for (const call of [() => root.querySelector(), () => root.querySelectorAll()]) {
      try { call(); return 'missing argument'; } catch (e) { if (!(e instanceof TypeError)) throw e; }
    }
  }
  return true;
})()
