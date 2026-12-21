(() => {
  const form = document.body.appendChild(document.createElement('form'));
  form.innerHTML = '<input value="first"><input type="checkbox" checked><textarea>note</textarea><input type="number" value="4">';
  const [text, box, area, number] = form.elements;
  text.value = 'typed';
  box.checked = false;
  area.value = 'changed';
  _host.__obscura_setFieldValue(number, 'value', '1e-');
  if (!number.validity.badInput) return 'bad input before reset';
  let resets = 0;
  form.addEventListener('reset', () => resets++);
  form.reset();
  if (resets !== 1 || text.value !== 'first' || !box.checked || number.validity.badInput || number.value !== '4') return 'reset values';
  text.setAttribute('value', 'second');
  box.removeAttribute('checked');
  if (text.value !== 'second' || box.checked) return 'not dirty after reset';
  form.addEventListener('reset', event => event.preventDefault(), {once: true});
  text.value = 'kept';
  form.reset();
  return text.value === 'kept' && resets === 2;
})()
