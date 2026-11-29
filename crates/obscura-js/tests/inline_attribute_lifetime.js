(() => {
  const e = document.body.appendChild(document.createElement('div'));
  const sheet = document.head.appendChild(document.createElement('style'));
  sheet.textContent = 'div[style=""] { --empty: yes }';
  e.style.setProperty('--gap', '2px');
  e.style.removeProperty('--gap');
  if (!e.matches('[style=""]') || getComputedStyle(e).getPropertyValue('--empty').trim() !== 'yes') return false;
  e.removeAttribute('style');
  e.style.removeProperty('--missing');
  if (e.hasAttribute('style')) return false;
  e.style.cssText = '';
  return e.hasAttribute('style');
})()
