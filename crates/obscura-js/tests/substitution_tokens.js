(() => {
  const host = document.body.appendChild(document.createElement('div'));
  host.style.color = 'blue';
  const child = host.appendChild(document.createElement('div'));
  child.style.cssText = '--bad:3px; --quote:"var(--bad)"; color:red; color:var(--bad)';
  const style = getComputedStyle(child);
  const sheet = document.head.appendChild(document.createElement('style'));
  sheet.textContent = `@layer a { .rollback { --tone: green; } }
    @layer b { .rollback { --empty: ; --tone: var(--empty) revert-layer; } }
    .rollback { background-color: var(--tone); width: 7px; }
    .rollback { width: 19px; width: revert-rule; }`;
  sheet.textContent += `@layer floor { .rollback { height: 17px; } }
    @layer top { .rollback { height: 4px; } .rollback { all: revert-layer; } }`;
  child.className = 'rollback';
  const inline = host.appendChild(document.createElement('div'));
  inline.className = 'rollback';
  inline.setAttribute('style', 'width: 29px; width: revert-rule');
  if (getComputedStyle(inline).width !== '7px') return false;
  if (style.height !== '17px') return false;
  if (style.backgroundColor !== 'rgb(0, 128, 0)' || style.width !== '7px') return false;
  sheet.textContent += '.rollback { --: 4px; margin-left: var(--, 8px) }';
  if (style.marginLeft !== '8px') return false;
  sheet.textContent += '.rollback { --cycle: var(--cycle, 3px); --outside: var(--cycle, 4px) }' +
    'body {margin: 19px; margin: var(--missing-margin, revert)}';
  if (style.getPropertyValue('--cycle') || style.getPropertyValue('--outside').trim() !== '4px') return false;
  if (getComputedStyle(document.body).marginLeft !== '8px') return false;
  return style.color === 'rgb(0, 0, 255)' && style.getPropertyValue('--quote').trim() === '"var(--bad)"';
})()
