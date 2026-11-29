(() => {
  const node = document.body.appendChild(document.createElement('div'));
  const style = node.style;
  const computed = getComputedStyle(node);
  const names = Array.from(computed);
  const unique = new Set(names);
  for (const property of names) {
    if (!CSS.supports(property, 'inherit') || !(property in style)) return false;
  }
  node.style.cssText = 'box-shadow: 1px 1px red; mask-type:alpha';
  node.style.cssText = 'all:initial';
  if (computed.boxShadow !== 'none' || computed.maskType !== 'luminance') return false;
  node.style.cssText = 'display:block;writing-mode:vertical-rl;direction:rtl;height:32px;margin-bottom:9px;position:absolute;right:7px';
  if (computed.inlineSize !== '32px' || computed.marginInlineStart !== '9px' || computed.insetBlockStart !== '7px') return false;
  if (!names.includes('margin-inline-start') || !names.includes('block-size')) return false;
  if (!names.includes('-webkit-box-decoration-break')) return false;
  style.boxDecorationBreak = 'clone';
  if (computed.getPropertyValue('-webkit-box-decoration-break') !== 'clone') return false;
  style.setProperty('-webkit-box-decoration-break', 'slice');
  if (computed.boxDecorationBreak !== 'slice' || style.boxDecorationBreak !== 'clone') return false;
  if (!names.includes('container-name') || !names.includes('container-type')) return false;
  style.container = String.raw`panel\+sidebar section / inline-size`;
  if (computed.containerName !== String.raw`panel\+sidebar section` || computed.containerType !== 'inline-size') return false;
  if (style.containerName !== computed.containerName || style.containerType !== computed.containerType) return false;
  if (computed.container !== style.container) return false;
  style.containerName = 'section default';
  if (style.containerName === 'section default' || CSS.supports('container-name', 'section default')) return false;
  style.containerName = 'attr(data-container type(<custom-ident>), spare)';
  if (!CSS.supports('container-name', style.containerName) || style.containerName !== 'attr(data-container type(<custom-ident>), spare)') return false;
  style.container = 'revert-rule';
  if (style.containerType !== 'revert-rule' || style.container !== 'revert-rule' || CSS.supports('container-name', 'a revert-rule')) return false;
  style.container = 'none / normal';
  if (style.container !== 'none' || computed.containerName !== 'none' || computed.containerType !== 'normal') return false;
  return unique.size === names.length && names.join() === names.slice().sort().join()
    && names.includes('animation-delay') && names.includes('box-decoration-break')
    && !names.includes('border') && !names.includes('all')
    && ('scrollbarGutter' in style) && ('-webkit-box-decoration-break' in style)
    && ('webkitBoxDecorationBreak' in style) && CSS.supports('all', 'revert-layer');
})()
