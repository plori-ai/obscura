(() => {
  const el = document.body.appendChild(document.createElement('div'));
  el.style.perspective = '39px';
  const a = el.animate({perspective:['8px','32px']}, {duration:1000,easing:'linear(-1, 2)'});
  a.pause();
  const at = t => { a.currentTime = t; return getComputedStyle(el).perspective; };
  return at(100) === '0px' && at(500) === '20px' && at(750) === '38px';
})()
