(() => {
  const form = document.body.appendChild(document.createElement('form'));
  form.innerHTML = '<style>input:required { --r: yes } textarea:read-write { --w: yes }</style>'
    + '<input id=a required><input id=b type=checkbox checked><input id=c type=hidden required><input id=d readonly>'
    + '<textarea id=e></textarea><select id=f required><option id=g selected>x</option><option id=n>y</option></select>'
    + '<button id=h>go</button><button id=i>again</button><input id=l type=submit form=elsewhere>'
    + '<div id=j contenteditable><span id=k></span><b id=m contenteditable=false></b></div>';
  const $ = id => document.getElementById(id), m = (id, s) => $(id).matches(s);
  const checks = [
    m('a', ':required'), !m('a', ':optional'), m('b', ':optional'), m('b', ':default'), !m('c', ':required'),
    m('c', ':optional'), m('d', ':read-only'), !m('d', ':read-write'), m('e', ':read-write'), m('f', ':required'),
    m('g', ':default'), !m('n', ':default'), m('h', ':default'), !m('i', ':default'), !m('l', ':default'),
    m('j', ':read-write'), m('k', ':read-write'), m('m', ':read-only'), document.body.matches(':read-only'),
    document.querySelectorAll('form :optional').length === 7,
  ];
  if (checks.some(ok => !ok)) return checks.map(Number).join('');
  const read = (id, name) => getComputedStyle($(id)).getPropertyValue(name).trim();
  if (read('a', '--r') !== 'yes' || read('e', '--w') !== 'yes') return 'initial styles';
  $('a').removeAttribute('required');
  $('e').readOnly = true;
  $('h').type = 'button';
  return read('a', '--r') === '' && read('e', '--w') === '' && m('i', ':default') && m('a', ':optional');
})()
