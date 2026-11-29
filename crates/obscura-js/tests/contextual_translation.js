(() => {
  document.documentElement.style.fontSize = '13px';
  const parent = document.body.appendChild(document.createElement('section'));
  parent.style.cssText = 'font-size:18px;width:200px;height:80px';
  const child = parent.appendChild(document.createElement('div'));
  child.style.cssText = 'font-size:9px;width:60px;height:20px;translate:inherit';
  const control = document.body.appendChild(document.createElement('div'));
  for (const [source,absolute] of [
    ['calc(2em + 17%) calc(1rem - 3%)', 'calc(36px + 17%) calc(13px - 3%)'],
    ['min(3em, 40%) max(1rem, 10%)', 'min(54px, 40%) max(13px, 10%)'],
    ['calc(8% + 1em - 3px) 0px 2rem','calc(8% + 15px) 0px 26px'],
  ]) {
    parent.style.translate = source;
    control.style.translate = absolute;
    const expected = getComputedStyle(control).translate;
    if (expected === 'none' || getComputedStyle(parent).translate !== expected ||
        getComputedStyle(child).translate !== expected) return false;
  }
  for (const [source,expected] of [
    ['4em calc(0% + 0px)', '72px 0%'],
    ['calc(1em - 18px + 0%) 2px', '0% 2px'],
    ['calc(1em - 18px) 2px', '0px 2px'],
  ]) {
    parent.style.translate = source;
    if (getComputedStyle(parent).translate !== expected) return false;
  }
  return true;
})()
