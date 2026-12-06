(() => {
  for (const type of ['checkbox', 'radio', 'text', 'button']) {
    const input = document.createElement('input');
    input.type = type;
    input.indeterminate = true;
    const copy = input.cloneNode();
    if (!copy.indeterminate) return type;
    input.indeterminate = false;
    if (input.cloneNode().indeterminate) return type + ' cleared';
  }
  return true;
})()
