(() => {
 const style=document.head.appendChild(document.createElement('style'));
 const target=document.body.appendChild(document.createElement('div'));
 document.body.style.setProperty('--n','3');
 style.textContent='@property --n { syntax:"<number>";inherits:true;initial-value:1}';
 target.style.cssText='opacity:.2; margin-left: 13px; --n: 5; color: blue';
 document.body.style.color='red';
 const out={};
 for(const k of ['revert','revert-layer']) {
  const endpoints={opacity:k,marginLeft:k,'--n':k,color:k};
  const a=target.animate([endpoints,endpoints],1000);a.pause();a.currentTime=500;
  const cs=getComputedStyle(target);out[k]=[cs.opacity,cs.marginLeft,cs.getPropertyValue('--n'),cs.color];a.cancel();
 }
 const expected = {
  revert: ['1','0px','3','rgb(255, 0, 0)'],
  'revert-layer': ['0.2','13px','5','rgb(0, 0, 255)']
 };
 if (JSON.stringify(expected) !== JSON.stringify(out)) throw new Error(JSON.stringify(out));
 return true;
})()
