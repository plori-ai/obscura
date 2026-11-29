(() => {
  const sheet = document.createElement('style');
  sheet.textContent = '@container style(1em < --unit <= 3em) { .target { color:green } }';
  document.head.append(sheet);
  const host = document.body.appendChild(document.createElement('div'));
  host.style.cssText = 'font-size:10px; --unit:24px';
  const target = host.appendChild(document.createElement('span'));
  target.className = 'target';
  if (getComputedStyle(target).color !== 'rgb(0, 128, 0)') return false;
  host.style.setProperty('--unit', '8px');
  return getComputedStyle(target).color === 'rgb(0, 0, 0)';
})()
