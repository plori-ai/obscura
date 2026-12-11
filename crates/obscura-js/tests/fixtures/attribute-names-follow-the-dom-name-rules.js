(() => {
  const el = document.createElement('div');
  el.setAttributeNS('http://www.w3.org/1999/xhtml', 'abc:ä', 'v');
  if (el.getAttributeNS('http://www.w3.org/1999/xhtml', 'ä') !== 'v') return 'non-ASCII local name';
  for (const name of ['x:y:x', ':', '0', 'invalid^Name', '~']) {
    el.setAttribute(name, name);
    if (el.getAttribute(name) !== name) return 'valid ' + name;
  }
  for (const name of ['', 'a b', 'a/b', 'a=b', 'a>b']) {
    for (const call of [() => el.setAttribute(name, ''), () => el.toggleAttribute(name)]) {
      try { call(); return 'accepted ' + JSON.stringify(name); } catch (e) { if (e.name !== 'InvalidCharacterError') throw e; }
    }
  }
  try { el.setAttributeNS('urn:x', 'b:', ''); return 'empty local name'; } catch (e) { if (e.name !== 'InvalidCharacterError') throw e; }
  el.setAttributeNS('urn:x', 'a:b:c', 'v');
  const split = el.getAttributeNodeNS('urn:x', 'b');
  if (!split || split.prefix !== 'a' || split.name !== 'a:b') return 'strict split';
  try { el.setAttributeNS('urn:x', 'a::c', ''); return 'empty second part'; } catch (e) { if (e.name !== 'InvalidCharacterError') throw e; }
  return document.createAttribute('Ä').name === 'ä' || document.createAttribute('Ä').name === 'Ä';
})()
