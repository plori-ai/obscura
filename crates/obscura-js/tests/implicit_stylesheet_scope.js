(() => {
  document.body.innerHTML = '<article><b></b></article><aside><b></b></aside>';
  const [a, b] = document.querySelectorAll('b');
  const style = document.createElement('style');
  style.textContent = '@scope { :scope { --root: yes } b { opacity: .375 } }';
  a.parentNode.append(style);
  const values = () => [a, b].map(e => getComputedStyle(e).opacity).join('/');
  if (values() !== '0.375/1') return false;
  b.parentNode.append(style);
  const fresh = a.parentNode.appendChild(document.createElement('b'));
  return getComputedStyle(fresh).opacity === '1' && getComputedStyle(b).opacity === '0.375' && getComputedStyle(b.parentNode).getPropertyValue('--root').trim() === 'yes';
})()
