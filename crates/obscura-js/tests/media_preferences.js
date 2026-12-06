(() => {
  const sheet = document.createElement('style');
  sheet.textContent = '@media (overflow-block:paged) { body { color:red } } @media not all and (prefers-contrast:other) { body { color:blue } }';
  document.head.append(sheet);
  return matchMedia('(overflow-block:scroll)').matches && matchMedia('(prefers-contrast:no-preference)').matches &&
    !matchMedia('not all and (prefers-contrast:other)').matches && getComputedStyle(document.body).color === 'rgb(0, 0, 0)';
})()
