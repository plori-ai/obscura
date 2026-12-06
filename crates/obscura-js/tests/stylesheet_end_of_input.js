(() => {
  const node = document.body.appendChild(document.createElement("aside"));
  const sheet = document.head.appendChild(document.createElement("style"));
  sheet.textContent = 'aside { @media all { --gap: calc(2px + 3px';
  node.style.paddingTop = 'var(--gap)';
  if (getComputedStyle(node).paddingTop !== '5px') return false;
  sheet.textContent = 'aside { --marker: done; /* an unterminated comment';
  return getComputedStyle(node).getPropertyValue('--marker').trim() === 'done';
})()
