(() => {
  const box = document.body.appendChild(document.createElement('main'));
  box.innerHTML = '<section class="wrap"><article class="root stop"><b></b><aside class="stop"><i></i></aside></article></section><article class="root"><b></b></article>';
  const sheet = document.head.appendChild(document.createElement('style'));
  sheet.textContent = '.wrap { @scope (.root) to (> .stop) { --mark: root; > b { --direct: yes } } }'
    + '@scope (.root) to (& > aside) { :scope { --seen: yes } i { --inside: yes } }';
  const [a, b] = box.querySelectorAll('article');
  const get = (el, name) => getComputedStyle(el).getPropertyValue(name).trim();
  return get(a, '--mark') === 'root' && get(b, '--mark') === '' && get(a.firstChild, '--direct') === 'yes'
    && get(b.firstChild, '--direct') === '' && get(a, '--seen') === 'yes'
    && get(a.querySelector('i'), '--inside') === '';
})()
