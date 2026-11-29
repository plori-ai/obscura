(() => {
  document.documentElement.style.fontSize = '31px';
  const el = document.body.appendChild(document.createElement('div'));
  el.style.fontSize = '19px';
  el.style.animationRangeStart = 'entry calc(4px + 7% + 8px)';
  if (el.style.animationRangeStart !== 'entry calc(7% + 12px)') return false;
  el.style.animationRangeEnd = 'exit calc(sign(1rem - 29px) * 8%)';
  if (getComputedStyle(el).animationRangeEnd !== 'exit 8%') return false;
  el.style.animationRangeStart = 'entry calc(2em + 1rem)';
  return getComputedStyle(el).animationRangeStart === 'entry 69px';
})()
