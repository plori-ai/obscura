(() => {
  const box = document.body.appendChild(document.createElement('div'));
  const owner = document.head.appendChild(document.createElement('style'));
  owner.textContent = '@media all and (min-width:2em) and (orientation:landscape) { div { --matched: yes } }'
    + '@media (width > 100000px) or (height >= 1px) { div { --either: yes } }'
    + '@media not ((width < 1px) or (height < 1px)) { div { --negated: yes } }'
    + '@media (1px <= width < 100000px) { div { --range: yes } }'
    + '@media (width > 100000px), print { div { --wide: yes } }';
  if (owner.sheet.cssRules[0].conditionText !== '(min-width: 2em) and (orientation: landscape)') return false;
  if (owner.sheet.cssRules[1].media.length !== 1 || owner.sheet.cssRules[4].media.length !== 2) return false;
  if (matchMedia('not or').media !== 'not all' || matchMedia('(color').media !== '(color)') return false;
  if (matchMedia('(width > 1px) and (height > 1px) or (color)').media !== 'not all') return false;
  const threshold = innerWidth / 16;
  const style = getComputedStyle(box);
  const value = name => style.getPropertyValue(name).trim();
  return matchMedia('(min-width: ' + threshold + 'em)').matches
    && !matchMedia('(width < ' + threshold + 'em)').matches
    && matchMedia('(width > 100000px) or (orientation)').matches
    && matchMedia('not ((width > 100000px) or (height > 100000px))').matches
    && matchMedia('(1px < width < 100000px)').matches
    && !matchMedia('(1px < width < 2px)').matches
    && matchMedia('(width /* > */ >= 1px)').matches
    && matchMedia('(resolution:calc(.5dppx + .5dppx))').media === '(resolution: calc(1dppx))'
    && matchMedia('(aspect-ratio:3/2)').media === '(aspect-ratio: 3 / 2)'
    && value('--matched') === (innerWidth > innerHeight ? 'yes' : '')
    && value('--either') === 'yes' && value('--negated') === 'yes'
    && value('--range') === 'yes' && value('--wide') === '';
})()
