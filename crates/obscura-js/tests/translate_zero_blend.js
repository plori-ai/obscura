(() => {
  const committed = (from, to, p) => {
    const el = document.body.appendChild(document.createElement('div'));
    el.style.cssText = 'width:40px;height:30px';
    const a = el.animate({transform: [from, to]}, 1000);
    a.pause(); a.currentTime = p * 1000; a.commitStyles();
    const value = el.style.transform;
    a.cancel(); el.remove();
    return value;
  };
  const cases = [
    ['translateY(0%)', 'translateX(50%)', 'translate(15%)'],
    ['translate(20px, 0%)', 'translate(0%, 0px)', 'translate(14px)'],
    ['translate3d(0%, 0px, 0px)', 'translate3d(30px, 0%, 5px)', 'translate3d(9px, 0%, 1.5px)'],
    ['translate(0px, 20px)', 'translate(50%, 20px)', 'translate(15%, 20px)'],
    ['translate(10px, 7%)', 'translate(50%, 7px)', 'translate(calc(15% + 7px), calc(4.9% + 2.1px))'],
  ];
  const failures = cases.map(([f, t, want]) => [f, t, committed(f, t, 0.3), want]).filter(([, , got, want]) => got !== want);
  return failures.length === 0 || failures;
})()
