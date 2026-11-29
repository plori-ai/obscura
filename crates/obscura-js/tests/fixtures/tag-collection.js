(() => {
  const root = document.createElement('div');
  const found = root.getElementsByTagName('p:NAME');
  const any = root.getElementsByTagNameNS('urn:tag', '*');
  const size = found.length;
  const el = document.createElementNS('urn:tag', 'p:NAME');
  el.id = 'target';
  root.appendChild(el);
  return [size, found.length, found.target === el, any[0] === el,
    root.getElementsByTagName('NAME').length, document.textContent, document.doctype.textContent];
})()
