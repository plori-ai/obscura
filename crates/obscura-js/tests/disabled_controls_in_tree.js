(() => {
  const field = document.body.appendChild(document.createElement('fieldset'));
  field.innerHTML = '<legend><button id="escape"></button></legend><legend><button id="inside"></button></legend><select><optgroup><option></option></optgroup></select>';
  const [escaped, inside] = field.querySelectorAll('button');
  const control = field.querySelector('select'), group = field.querySelector('optgroup'), option = field.querySelector('option');
  field.disabled = true;
  if (!escaped.matches(':enabled') || ![inside,control,group,option].every(e => e.matches(':disabled'))) return false;
  field.disabled = false;
  group.disabled = true;
  if (!option.matches(':disabled') || !control.matches(':enabled')) return false;
  group.disabled = false;
  return option.matches(':enabled') && !field.matches(':has(:disabled)');
})()
