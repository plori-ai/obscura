(() => {
  const box = document.body.appendChild(document.createElement('em'));
  const svg = document.body.appendChild(document.createElementNS('http://www.w3.org/2000/svg', 'svg'));
  for (const node of [box, svg]) {
    const cs = getComputedStyle(node);
    node.style.unicodeBidi = 'embed';
    if (cs.unicodeBidi !== 'embed') return false;
    node.style.unicodeBidi = 'isolate-override';
    if (cs.getPropertyValue('unicode-bidi') !== 'isolate-override') return false;
  }
  return true;
})()
