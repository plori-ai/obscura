(() => {
  const input = document.createElement('input');
  input.type = 'color';
  const cases = [['', '#000000'], ['#FFFFFF', '#ffffff'], [' #ffffff ', '#ffffff'], ['#fff', '#ffffff'], ['crimson', '#dc143c'],
    ['rgb(1,1,1,1)', '#010101'], ['hsl(120 100% 50%)', '#00ff00'], ['transparent', '#000000'], ['currentColor', '#000000'],
    ['foobar', '#000000'], ['#ffffff\u0000', '#000000'], ['#ffffff;', '#000000']];
  for (const [assigned, expected] of cases) {
    input.value = assigned;
    if (input.value !== expected) return `${assigned}: ${input.value}`;
  }
  const fresh = document.createElement('input');
  fresh.type = 'color';
  fresh.setAttribute('value', 'Bisque');
  return fresh.value === '#ffe4c4' && fresh.getAttribute('value') === 'Bisque';
})()
