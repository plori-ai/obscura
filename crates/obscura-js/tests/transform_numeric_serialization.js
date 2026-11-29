(() => {
  const el = document.body.appendChild(document.createElement('div'));
  el.style.translate = '27% 41.735678% 1.23456789px';
  el.style.rotate = '1 2 3 123.456789deg';
  const s = getComputedStyle(el);
  return s.translate === '27% 41.7357% 1.23457px' && s.rotate === '1 2 3 123.457deg';
})()
