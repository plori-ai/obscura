(() => {
  const form = document.body.appendChild(document.createElement('form'));
  form.innerHTML = '<input required><textarea required></textarea>';
  const [first, second] = form.elements;
  const events = [];
  first.addEventListener('invalid', event => {
    events.push('first');
    event.preventDefault();
    if (events.length === 1) second.required = false;
  });
  second.addEventListener('invalid', () => events.push('second'));
  const checked = form.checkValidity();
  const before = document.activeElement;
  second.required = true;
  const reported = form.reportValidity();
  return !checked && !reported && before !== first && before !== second &&
    events.join() === 'first,second,first,second' && document.activeElement === second;
})()
