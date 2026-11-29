(() => {
  const box = document.body.appendChild(document.createElement('div'));
  box.style.letterSpacing = 'clamp(none, 17px, 11px)';
  box.style.wordSpacing = 'clamp(7px, 4px, none)';
  box.style.fontSize = '20px';
  box.style.marginTop = 'min(2em, 44px)';
  const cs = getComputedStyle(box);
  return cs.letterSpacing === '11px' && cs.wordSpacing === '7px' && cs.marginTop === '40px';
})()
