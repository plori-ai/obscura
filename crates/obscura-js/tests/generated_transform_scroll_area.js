(() => {
  const style = document.head.appendChild(document.createElement('style'));
  const box = document.body.appendChild(document.createElement('main'));
  box.style.cssText = 'width:80px;height:60px;overflow:hidden';
  for (const pseudo of ['before','after']) {
    style.textContent = `main::${pseudo}{content:"";display:block;width:25px;height:20px;transform-origin:0 0;transform:var(--move)}`;
    for (const [transform,width,height] of [
      ['none',80,60], ['translate(91px,67px)',116,87], ['scale(5,4)',125,80]
    ]) {
      box.style.setProperty('--move',transform);
      if (box.scrollWidth !== width || box.scrollHeight !== height) return false;
    }
  }
  return true;
})()
