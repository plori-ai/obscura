(() => {
  const matrix = new DOMMatrix([2, -1, 1, 0, 1, 4, -1, 0, 0, 0, 2, 0, 20, 40, 20, 1]);
  const inverse = matrix.inverse();
  return inverse.m13 === -1 / 6 && matrix.multiply(inverse).isIdentity;
})()
