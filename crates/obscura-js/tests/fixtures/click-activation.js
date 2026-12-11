(() => {
  const input = document.createElement('input');
  input.type = 'checkbox';
  const child = input.appendChild(document.createTextNode('target'));
  const seen = [];
  input.onchange = () => seen.push('change');
  input.onclick = event => { seen.push(input.checked); if (event.cancelable) event.preventDefault(); };
  document.body.appendChild(input);
  child.dispatchEvent(new MouseEvent('click', {bubbles:true, cancelable:true}));
  seen.push(input.checked);
  child.dispatchEvent(new MouseEvent('click', {bubbles:true}));
  input.remove();
  input.click();
  return seen;
})()
