(() => {
  const sheet = document.createElement('style');
  sheet.textContent = '.nest { color: red; & {color:green} } .nest, #else { [title="&"] {color:blue} } .nest span {color:red}';
  document.head.append(sheet);
  const host = document.createElement('div');
  host.className = 'nest';
  const child = host.appendChild(document.createElement('span'));
  child.title = '&';
  document.body.appendChild(host);
  return getComputedStyle(host).color === 'rgb(0, 128, 0)' && getComputedStyle(child).color === 'rgb(0, 0, 255)';
})()
