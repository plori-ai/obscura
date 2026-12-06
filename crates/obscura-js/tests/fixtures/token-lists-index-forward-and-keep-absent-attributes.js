(() => {
  const el = document.createElement('div');
  el.classList.remove('a');
  el.classList.toggle('a', false);
  if (el.hasAttribute('class')) return 'empty update created the attribute';
  el.classList = ' b  c ';
  if (el.getAttribute('class') !== ' b  c ' || el.classList.length !== 2) return 'assignment forwards to value';
  if (el.classList[2] !== undefined || el.classList.item(2) !== null || el.classList[1] !== 'c') return 'indexing';
  el.classList.remove('b', 'c');
  return el.getAttribute('class') === '';
})()
