(() => {
  document.body.innerHTML = '<style>@scope (.inner) { i { color: red } } @scope (.outer) to (.cut) { i { color: blue } :scope { opacity: .5 } }</style><section class="outer"><i></i><div class="inner"><i></i></div><div class="cut"><i></i></div></section>';
  const section = document.querySelector('section');
  const colors = Array.from(section.querySelectorAll('i'), e => getComputedStyle(e).color);
  const rule = document.styleSheets[0].cssRules[1];
  return colors.join('|') === 'rgb(0, 0, 255)|rgb(255, 0, 0)|rgb(0, 0, 0)'
    && getComputedStyle(section).opacity === '0.5' && rule.start === '.outer' && rule.end === '.cut';
})()
