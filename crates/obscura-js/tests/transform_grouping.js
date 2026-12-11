(() => {
  const group = document.querySelector('section'), plane = group.firstElementChild;
  const width = () => plane.getBoundingClientRect().width;
  const depth = width();
  group.style.transformStyle = 'flat';
  const flat = width();
  if (flat === depth) return false;
  group.style.transformStyle = 'preserve-3d';
  group.style.position = 'absolute';
  for (const [name,value] of [['clip','rect(2px,90px,70px,3px)'],['clip-path','ellipse(42% 39%)'],
    ['mask-image','linear-gradient(white, black)'],['backdrop-filter','contrast(1.1)']]) {
    group.style.setProperty(name, value);
    if (Math.abs(width()-flat) > 0.001) return false;
    group.style.removeProperty(name);
  }
  return Math.abs(width()-depth) <= 0.001;
})()
