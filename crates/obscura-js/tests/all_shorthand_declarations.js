(() => {
  const style = document.createElement('div').style;
  style.direction = 'rtl';
  style.setProperty('all', 'revert');
  if (style.getPropertyValue('all') !== 'revert' || style.getPropertyValue('width') !== 'revert'
      || style.getPropertyValue('direction') !== 'rtl' || style.getPropertyValue('foo') !== ''
      || style.length !== 2 || style.cssText !== 'direction: rtl; all: revert;') return 'set ' + style.cssText;
  style.removeProperty('direction');
  style.removeProperty('width');
  if (style.cssText !== 'all: revert;' || style.length !== 1 || style.getPropertyValue('width') !== 'revert') return 'remove longhand';
  style.width = '50px';
  if (style.getPropertyValue('all') !== '' || style.getPropertyValue('width') !== '50px'
      || style.getPropertyValue('height') !== 'revert' || !style.cssText.includes('height: revert;')
      || !style.cssText.includes('width: 50px;')) return 'override';
  style.setProperty('all', 'unset', 'important');
  if (style.getPropertyValue('all') !== 'unset' || style.getPropertyPriority('all') !== 'important' || style.length !== 1) return 'later';
  style.removeProperty('all');
  style.setProperty('all', '10px');
  if (style.length !== 0) return 'invalid';
  style.setProperty('all', 'var(--Mixed)');
  if (style.getPropertyValue('all') !== 'var(--Mixed)') return 'variable';
  style.cssText = 'width: 1px !important; all: initial; height: 2px';
  if (style.getPropertyValue('width') !== '1px' || style.getPropertyPriority('width') !== 'important'
      || style.getPropertyValue('height') !== '2px' || style.getPropertyValue('color') !== 'initial' || style.length !== 3) return 'cascade';
  style.cssText = 'all: initial !important; width: 3px';
  return style.getPropertyValue('width') === 'initial' && style.length === 1;
})()
