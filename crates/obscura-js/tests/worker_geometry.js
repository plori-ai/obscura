(() => {
  const code = `
    let rejected = false;
    try { new self.DOMMatrix('matrix(1,0,0,1,3,5)'); } catch (e) { rejected = e instanceof TypeError; }
    const original = self.DOMMatrixReadOnly.fromMatrix({a:2});
    const copy = structuredClone(original).translate(3,4);
    postMessage(rejected && copy instanceof self.DOMMatrix && copy.e === 6 && copy.f === 4 &&
      !('setMatrixValue' in copy) && !Object.hasOwn(self.DOMMatrixReadOnly.prototype, 'toString') &&
      !('WebKitCSSMatrix' in self) && self.DOMMatrix.length === 0);
  `;
  const url = URL.createObjectURL(new Blob([code], {type:'text/javascript'}));
  const worker = new Worker(url);
  worker.onmessage = e => { window.workerGeometry = e.data; worker.terminate(); URL.revokeObjectURL(url); };
})()
