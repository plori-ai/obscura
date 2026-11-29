(() => {
  const target = document.body.appendChild(document.createElement('li'));
  target.className = 'item';
  const sheet = document.head.appendChild(document.createElement('style'));
  sheet.textContent = '.item { color: green } .item::marker { color: red; position: fixed }' +
    '.item::first-line { background-color: blue } .item::highlight(Exact) { color: red }';
  target.style.textTransform = 'lowercase';
  const marker = getComputedStyle(target, '::marker');
  if (marker.textTransform !== 'none' || marker.fontVariantNumeric !== 'tabular-nums') return false;
  sheet.textContent += '.item::marker { font-variant-numeric: proportional-nums }';
  if (marker.fontVariantNumeric !== 'proportional-nums') return false;
  return marker.color === 'rgb(255, 0, 0)' && marker.position === 'static'
    && getComputedStyle(target).color === 'rgb(0, 128, 0)'
    && getComputedStyle(target, ':first-line').backgroundColor === 'rgb(0, 0, 255)'
    && getComputedStyle(target, '::highlight(Exact)').color === 'rgb(255, 0, 0)'
    && getComputedStyle(target, '::highlight(exact)').color === 'rgb(0, 128, 0)'
    && getComputedStyle(target, '::marker()').length === 0;
})()
