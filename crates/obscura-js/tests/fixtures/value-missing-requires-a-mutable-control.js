(() => {
  for (const tag of ['input', 'textarea']) {
    for (const state of ['disabled', 'readonly']) {
      const control = document.createElement(tag);
      control.required = true;
      control.setAttribute(state, '');
      if (control.validity.valueMissing) return `${tag} ${state}`;
      control.removeAttribute(state);
      if (!control.validity.valueMissing) return `${tag} mutable`;
    }
  }
  const radio = document.createElement('input');
  radio.type = 'radio';
  radio.required = true;
  if (radio.validity.valueMissing) return 'radio without a name';
  radio.name = 'group';
  return radio.validity.valueMissing;
})()
