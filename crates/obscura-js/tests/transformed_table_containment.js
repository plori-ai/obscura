(() => {
  document.body.innerHTML = '<table><tbody><tr><td></td></tr><tr><td><div></div></td></tr></tbody></table>';
  const table = document.querySelector('table'), group = table.firstElementChild;
  const row = group.lastElementChild, child = row.querySelector('div');
  table.style.cssText = 'border-spacing:0;position:relative;width:144px';
  for (const cell of table.querySelectorAll('td')) cell.style.cssText = 'padding:0;height:48px';
  for (const owner of [group,row]) {
    owner.style.cssText = 'transform:translate(6px,3px);left:19px;top:23px';
    for (const position of ['absolute','fixed']) {
      child.style.cssText = 'position:'+position+';left:25%;top:50%;width:50%;height:25%';
      const a = owner.getBoundingClientRect(), b = child.getBoundingClientRect();
      if (b.x !== a.x + a.width / 4 || b.y !== a.y + a.height / 2 ||
          b.width !== a.width / 2 || b.height !== a.height / 4) return false;
    }
    owner.style.cssText = '';
  }
  return true;
})()
