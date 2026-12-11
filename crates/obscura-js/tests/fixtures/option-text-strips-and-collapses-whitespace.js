(() => {
  const option = document.createElement('option');
  option.innerHTML = '\t one \n\f two\r <b> three </b><script>ignored</script><svg><script>ignored</script></svg>  ';
  if (option.text !== 'one two three') return option.text;
  option.text = '  kept  ';
  return option.textContent === '  kept  ' && option.text === 'kept';
})()
