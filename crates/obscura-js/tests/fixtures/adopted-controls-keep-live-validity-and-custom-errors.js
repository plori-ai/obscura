(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const origin = frame.contentDocument;
  for (const tag of ['input', 'select', 'textarea', 'button']) {
    const control = origin.body.appendChild(origin.createElement(tag));
    const validity = control.validity;
    control.setCustomValidity('choose again');
    document.body.appendChild(control);
    if (control.validity !== validity || !validity.customError || control.validationMessage !== 'choose again') return false;
    control.setCustomValidity('');
    if (validity.customError || !validity.valid || control.validationMessage !== '') return false;
    origin.body.appendChild(control);
    if (control.validity !== validity || control.validity.customError) return false;
  }
  return true;
})()
