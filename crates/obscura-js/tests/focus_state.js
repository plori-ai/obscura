(() => {
  document.body.innerHTML = '<section><button>One</button></section><aside><input></aside>';
  const button = document.querySelector('button');
  const group = document.querySelector('section');
  const input = document.querySelector('input');
  button.focus();
  if (!button.matches(':focus-visible') || !group.matches(':focus-within') || getComputedStyle(button).outlineStyle !== 'auto') return false;
  button.style.colorScheme = 'dark';
  if (getComputedStyle(button).outlineColor !== 'rgb(238, 238, 238)') return false;
  button.style.outline = 'none';
  if (getComputedStyle(button).outlineStyle !== 'none') return false;
  input.focus();
  if (group.matches(':focus-within') || !input.matches(':focus-visible') || button.matches(':focus-visible')) return false;
  input.blur();
  if (document.querySelector(':focus-within')) return false;
  const shadow = group.attachShadow({mode:'open'});
  shadow.innerHTML = '<main><slot></slot></main>';
  button.focus();
  return shadow.querySelector('main').matches(':focus-within') && group.matches(':focus-within');
})()
