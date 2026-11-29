(() => {
  const form = document.body.appendChild(document.createElement('form'));
  const input = form.appendChild(document.createElement('input'));
  input.defaultValue = 'abc';
  input.value = 'abcde';
  input.setSelectionRange(5, 5);
  form.reset();
  if (input.selectionStart !== 3 || input.selectionEnd !== 3) return 'reset';
  input.value = ' https://example.org/ ';
  input.type = 'url';
  if (input.value !== 'https://example.org/') return 'url value';
  input.type = 'text';
  if (input.selectionStart !== 20 || input.selectionEnd !== 20) return 'url selection ' + input.selectionStart;
  input.type = 'color';
  input.type = 'text';
  return input.selectionStart === 0 && input.selectionEnd === 0 && input.selectionDirection === 'none';
})()
