(() => {
  const add = (parent, css) => { const n = document.createElement('div'); n.style.cssText = css; return parent.appendChild(n); };
  const box = 'position:absolute;left:0;top:0;width:80px;height:80px;';
  const root = add(document.body, box);
  const first = add(root, box+'transform:translateZ(40px)');
  const nested = add(first, box+'z-index:7');
  const second = add(root, box+'transform:translateZ(5px)');
  const top = () => document.elementFromPoint(35,35);
  if (top() !== second) return false;
  root.style.transformStyle = 'preserve-3d';
  if (top() !== nested) return false;
  second.style.transform = 'translateZ(80px)';
  return top() === second && document.elementsFromPoint(35,35).indexOf(nested) <
    document.elementsFromPoint(35,35).indexOf(first);
})()
