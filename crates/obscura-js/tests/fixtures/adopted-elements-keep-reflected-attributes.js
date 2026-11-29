(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const foreign = frame.contentDocument;
  const input = foreign.body.appendChild(foreign.createElement('input'));
  input.required = true;
  input.maxLength = 4;
  document.body.appendChild(input);
  if (!input.required || input.maxLength !== 4 || !input.willValidate || input.validity.valid) return false;
  input.required = false;
  input.disabled = true;
  return !input.hasAttribute('required') && input.hasAttribute('disabled') && !input.willValidate &&
    input.validationMessage === '';
})()
