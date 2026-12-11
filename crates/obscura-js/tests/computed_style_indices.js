(() => {
  const element = document.body.appendChild(document.createElement('div'));
  element.style.setProperty('--Theme', 'gold');
  element.style.setProperty('--theme', 'silver');
  const style = getComputedStyle(element);
  const names = Array.from({length: style.length}, (_, i) => style[i]);
  if (names.length === 0 || !names.includes('display')) throw new Error('missing computed property indices');
  if (!names.every((name, i) => name === style.item(i))) throw new Error('item and index disagree');
  if (style.getPropertyValue('--Theme') !== 'gold' || style.getPropertyValue('--theme') !== 'silver')
    throw new Error('custom property case');
  element.remove();
  return style.length === 0 && style[0] === undefined;
})()
