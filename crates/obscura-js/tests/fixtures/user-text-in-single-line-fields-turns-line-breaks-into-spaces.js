(() => {
  for (const type of ['text', 'search', 'tel', 'password', 'url', 'email']) {
    const input = document.createElement('input');
    input.type = type;
    _host.__obscura_setFieldValue(input, 'value', 'a\r\nb\nc');
    if (input.value !== 'a b c') return type;
    input.value = 'a\r\nb';
    if (input.value !== 'ab') return type + ' script';
  }
  const area = document.createElement('textarea');
  _host.__obscura_setFieldValue(area, 'value', 'a\nb');
  return area.value === 'a\nb';
})()
