(() => {
  const a = document.body.appendChild(document.createElement('i'));
  const b = document.body.appendChild(document.createElement('i'));
  a.style.letterSpacing = 'max(7pt, 2px)';
  b.style.letterSpacing = '7pt';
  return getComputedStyle(a).letterSpacing === getComputedStyle(b).letterSpacing;
})()
