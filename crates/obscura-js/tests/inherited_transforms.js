(() => {
  const parent = document.querySelector('section'), child = parent.firstElementChild;
  const values = () => {
    const style = getComputedStyle(child);
    return [style.transform, style.translate, style.perspective].join('|');
  };
  if (values() !== 'matrix(1, 0, 0, 1, 12, 0)|10% 24px|192px') return false;
  parent.style.fontSize = '15px';
  if (values() !== 'matrix(1, 0, 0, 1, 15, 0)|10% 30px|240px') return false;
  child.style.perspective = 'unset';
  return getComputedStyle(child).perspective === 'none';
})()
