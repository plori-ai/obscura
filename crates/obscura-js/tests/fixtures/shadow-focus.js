(() => {
  const host = document.body.appendChild(document.createElement('section'));
  const outer = host.attachShadow({mode:'closed', delegatesFocus:true});
  const nestedHost = document.createElement('div');
  const nested = nestedHost.attachShadow({mode:'open', delegatesFocus:true});
  nested.innerHTML = '<input autofocus>';
  outer.appendChild(nestedHost);
  const field = nested.firstChild;
  host.focus();
  const result = [document.activeElement === host, outer.activeElement === nestedHost,
    nested.activeElement === field, host.matches(':focus'), nestedHost.matches(':focus')];
  document.body.appendChild(field);
  result.push(!host.matches(':focus'), outer.activeElement === null);
  return result;
})()
