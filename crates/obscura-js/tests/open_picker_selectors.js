(() => {
  document.body.innerHTML = '<details open></details><dialog></dialog><select></select><p open></p>';
  const [details, dialog, select] = document.body.children;
  if (document.querySelectorAll(':open').length !== 1 || !details.matches(':open')) return false;
  details.removeAttribute('open');
  dialog.setAttribute('open', '');
  if (document.querySelector(':open') !== dialog) return false;
  for (const suffix of ['::picker(SELECT)', '::checkmark', '::picker-icon']) {
    if (select.matches('select' + suffix) || document.querySelector(suffix)) return false;
    if (!CSS.supports('selector(select' + suffix + ')')) return false;
  }
  for (const selector of ['::picker()', '::picker(unknown)', '::picker(select, select)']) {
    try { document.querySelector(selector); } catch (e) { if (e.name === 'SyntaxError') continue; }
    return false;
  }
  return true;
})()
