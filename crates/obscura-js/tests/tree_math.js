(() => {
  const parent = document.body.appendChild(document.createElement('section'));
  parent.innerHTML = '<i></i><b></b>';
  const target = parent.lastElementChild;
  target.style.cssText = 'font-size: 20px; z-index: calc(sibling-index() * sign(1em - 10px))';
  if (getComputedStyle(target).zIndex !== '2') return false;
  parent.firstElementChild.remove();
  return getComputedStyle(target).zIndex === '1';
})()
