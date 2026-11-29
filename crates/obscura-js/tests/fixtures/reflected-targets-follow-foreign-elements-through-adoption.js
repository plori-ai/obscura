(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const foreign = frame.contentDocument;
  const button = document.body.appendChild(document.createElement('button'));
  const target = foreign.createElementNS('urn:example', 'target');
  button.commandForElement = target;
  if (button.commandForElement !== null || button.getAttribute('commandfor') !== '') return false;
  document.body.appendChild(target);
  if (button.commandForElement !== target) return false;
  for (const invalid of [foreign.createTextNode('x'), Object.create(Element.prototype), {_nid:target._nid}]) {
    try { button.commandForElement = invalid; return false; } catch (e) { if (!(e instanceof TypeError)) throw e; }
  }
  foreign.body.appendChild(target);
  return button.commandForElement === null;
})()
