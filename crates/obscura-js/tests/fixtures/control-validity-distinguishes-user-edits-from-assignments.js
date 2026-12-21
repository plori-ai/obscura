(() => {
  for (const tag of ['input', 'textarea']) {
    const control = document.body.appendChild(document.createElement(tag));
    control.minLength = 7;
    control.value = 'short';
    if (control.validity.tooShort) return false;
    _host.__obscura_setFieldValue(control, 'value', 'user');
    if (!control.validity.tooShort) return false;
    control.maxLength = 3;
    if (!control.validity.tooLong) return false;
    control.value = 'script';
    if (control.validity.tooLong || control.validity.tooShort) return false;
  }
  const number = document.createElement('input');
  number.type = 'number';
  _host.__obscura_setFieldValue(number, 'value', '1e-');
  if (!number.validity.badInput || number.value !== '') return false;
  _host.__obscura_setFieldValue(number, 'value', '1e-2');
  if (number.validity.badInput || number.valueAsNumber !== 0.01) return false;
  number.value = '1e-';
  return number.value === '' && !number.validity.badInput;
})()
