(() => {
  const input = document.createElement('input');
  input.value = 'changed';
  input.type = 'hidden';
  if (input.value !== 'changed' || input.getAttribute('value') !== 'changed') return 'value to default mode';
  input.setAttribute('value', 'attribute');
  input.type = 'text';
  if (input.value !== 'attribute') return 'default to value mode';
  input.setAttribute('value', 'follows');
  if (input.value !== 'follows') return 'not dirty after the change';
  input.value = 'abc';
  input.type = 'number';
  if (input.value !== '') return 'sanitized for the new type';
  input.type = 'text';
  if (input.value !== '') return 'sanitized value is kept';
  const box = document.createElement('input');
  box.value = '';
  box.setAttribute('type', 'checkbox');
  if (box.value !== 'on' || box.hasAttribute('value')) return 'empty value is not written';
  return true;
})()
