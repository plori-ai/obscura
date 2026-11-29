(() => {
  const host = document.createElement('section');
  host.innerHTML = '<input placeholder="hint"><bdi>אב</bdi><span></span>';
  host.setAttribute('dir', 'auto');
  document.body.appendChild(host);
  const input = host.querySelector('input'), span = host.querySelector('span');
  const style = document.createElement('style');
  style.textContent = 'input:placeholder-shown {width: 48px} input:not(:placeholder-shown) {width: 94px}';
  document.head.appendChild(style);
  if (!span.matches(':dir(ltr)') || !host.querySelector('bdi:dir(RTL)') || host.matches(':dir(other)'))
    throw new Error('incorrect initial direction');
  span.textContent = '123אב';
  if (!host.matches(':dir(rtl)') || !input.matches(':dir(rtl)')) throw new Error('direction did not update');
  if (!input.matches(':placeholder-shown') || input.offsetWidth !== 48) throw new Error('missing placeholder');
  input.value = 'value';
  if (input.matches(':placeholder-shown') || input.offsetWidth !== 94) throw new Error('stale control state');
  const sheet = new CSSStyleSheet();
  sheet.insertRule('& > em { color: red }');
  return sheet.cssRules[0].selectorText === '& > em' && !input.matches(':dir(auto)');
})()
