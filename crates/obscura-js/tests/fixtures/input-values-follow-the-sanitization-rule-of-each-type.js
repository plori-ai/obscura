(() => {
  const input = document.createElement('input');
  const cases = [
    ['text', 'a\r\nb', 'ab'], ['search', ' x\n', ' x'], ['tel', '1\r2', '12'], ['password', 'p\nw', 'pw'],
    ['url', ' \thttps://example.org/\n ', 'https://example.org/'], ['email', ' user@example.org ', 'user@example.org'],
    ['number', '12.5', '12.5'], ['number', '+1', ''], ['number', '1.', ''], ['number', '0x10', ''], ['number', '1e400', ''],
    ['range', '', '50'], ['range', '150', '100'], ['range', '7.4', '7'], ['range', '7.5', '8'],
    ['color', '#AbCdEf', '#abcdef'],
    ['date', '2024-02-30', ''], ['date', '2024-02-29', '2024-02-29'], ['month', '2024-13', ''], ['week', '2024-W01', '2024-W01'],
    ['time', '25:00', ''], ['datetime-local', '2024-01-02 03:04:00', '2024-01-02T03:04'], ['datetime-local', '2024-01-02T3:04', ''], ['datetime-local', '2024-01-02T03:04:00', '2024-01-02T03:04'], ['datetime-local', '2000-01-01T12:30:00.040', '2000-01-01T12:30:00.04'], ['datetime-local', '2000-01-01T12:30:00.5', '2000-01-01T12:30:00.5'],
    ['unknown', 'a\nb', 'ab'],
  ];
  for (const [type, assigned, expected] of cases) {
    input.setAttribute('type', type);
    input.value = assigned;
    if (input.value !== expected) return `${type}: ${JSON.stringify(input.value)}`;
  }
  const multiple = document.createElement('input');
  multiple.type = 'email';
  multiple.multiple = true;
  multiple.value = ' a@example.org , b@example.org\n';
  if (multiple.value !== 'a@example.org,b@example.org') return 'multiple email';
  const stepped = document.createElement('input');
  stepped.type = 'range';
  stepped.min = '1';
  stepped.max = '10';
  stepped.step = '4';
  stepped.value = '10';
  if (stepped.value !== '9') return 'range step below max';
  const defaulted = document.createElement('input');
  defaulted.type = 'number';
  defaulted.setAttribute('value', 'abc');
  if (defaulted.value !== '') return 'default value sanitized';
  for (const type of ['hidden', 'checkbox', 'submit']) {
    const control = document.createElement('input');
    control.type = type;
    control.value = 'kept\nas is';
    if (control.getAttribute('value') !== 'kept\nas is' || control.value !== 'kept\nas is') return `${type} sets the attribute`;
  }
  return true;
})()
