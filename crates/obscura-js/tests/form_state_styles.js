(() => {
  const box = document.body.appendChild(document.createElement('div'));
  box.innerHTML = '<style>input:checked { --checked: yes } input:placeholder-shown { --empty: yes }'
    + ' div:has(input:checked) { --group: on }</style><input type="checkbox"><input placeholder="name">';
  const [check, text] = box.querySelectorAll('input');
  const read = (el, name) => getComputedStyle(el).getPropertyValue(name).trim();
  if (read(check, '--checked') || read(box, '--group') || read(text, '--empty') !== 'yes') return false;
  check.checked = true;
  text.value = 'typed';
  if (read(check, '--checked') !== 'yes' || read(box, '--group') !== 'on' || read(text, '--empty')) return false;
  check.checked = false;
  text.value = '';
  return !read(check, '--checked') && !read(box, '--group') && read(text, '--empty') === 'yes';
})()
