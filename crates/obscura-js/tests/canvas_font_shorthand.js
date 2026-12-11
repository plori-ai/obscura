(() => {
  const canvas = document.body.appendChild(document.createElement('canvas'));
  canvas.style.font = '20px serif';
  const ctx = canvas.getContext('2d');
  ctx.font = '1Q serif';
  if (ctx.font !== '0.944882px serif') return false;
  ctx.save();
  ctx.font = 'bold calc(3em / 2)/1.5 sans-serif';
  if (ctx.font !== 'bold 30px sans-serif') return false;
  const width = ctx.measureText('canvas').width;
  ctx.font = 'inherit';
  if (ctx.font !== 'bold 30px sans-serif') return false;
  ctx.restore();
  return ctx.font === '0.944882px serif' && ctx.measureText('canvas').width < width;
})()
