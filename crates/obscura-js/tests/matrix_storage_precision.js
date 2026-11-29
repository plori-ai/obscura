(() => {
  const f = Math.fround;
  const rad = d => d * Math.PI / 180;
  const D = (...a) => new DOMMatrix(...a);
  const zero = v => Object.is(v, 0);
  const negativeZero = v => Object.is(v, -0);
  const checks = {
    identityTranslationsAddInSinglePrecision: D().translate(0.1).translate(0.2).e === f(f(0.1) + f(0.2)),
    cssTranslationsAddInSinglePrecision: D('translate(0.1px) translate(0.25px, 0.7px)').e === f(f(0.1) + f(0.25)),
    scaleThenTranslateMultipliesInSinglePrecision: D().scale(1.1).translate(0.3, 0.7).f === f(f(1.1) * f(0.7)),
    reciprocalScalesCancel: D().scale(1 / 3).scale(3).a === f(f(1 / 3) * 3),
    scaleOriginComposesInSinglePrecision: D().scale(1.1, 1.3, 1, 0.7, 0.9).e === f(f(0.7) + f(f(1.1) * f(-0.7))),
    outOfRangeTranslationStaysFinitePerAxis: D().translate(1e40, -3e38).f === f(-3e38) && D().translate(1e40).e === Infinity,
    zeroRotationKeepsSinglePrecision: D().rotate(360).translate(0.1).translate(0.2).e === f(f(0.1) + f(0.2)),
    zeroSkewKeepsSinglePrecision: D().skewX(0).translate(0.1).translate(0.2).e === f(f(0.1) + f(0.2)),
    explicitValuesComposeInDoublePrecision: D([1, 0, 0, 1, 0.2, 0]).translate(0.1).e === 0.2 + f(0.1),
    rotatedMatricesComposeInDoublePrecision: D().rotate(30).translate(0.1).e === Math.cos(rad(30)) * f(0.1),
    copiesKeepSinglePrecision: new DOMMatrixReadOnly().translate(0.1).translate(0.2).e === f(f(0.1) + f(0.2)),
    singlePrecisionInverse: D().scale(3).inverse().a === f(1 / 3) && negativeZero(D().scale(3).inverse().e),
    perspectiveDepthStaysDouble: D('perspective(333.333333px)').m34 === -1 / 333.333333,
    eighthTurnsAreExact: D().rotate(45).a === Math.SQRT2 / 2 && D().rotate(135).a === -Math.SQRT2 / 2,
    obtuseAnglesReduceByOctant: D().rotate(100).a === -Math.sin(rad(10)) && D().rotate(100).b === Math.cos(rad(10)),
    skewTangentConvertsDegreesInOrder: D().skewX(89.99).c === Math.tan(89.99 * Math.PI / 180),
    planarInverseUsesReciprocalDeterminant: (() => {
      const inverse = D([1, 2, 3, 4, 5, 6]).inverse(), k = 1 / (1 * 4 - 2 * 3);
      return inverse.a === 4 * k && inverse.f === (2 * 5 - 1 * 6) * k && zero(inverse.m13) && zero(inverse.m43);
    })(),
    determinantBelowSinglePrecisionRangeIsSingular: Number.isNaN(D([1e-19, 0, 0, 1e-19, 0, 0]).inverse().a),
    determinantAboveSinglePrecisionRangeIsSingular: Number.isNaN(D([1e20, 0, 0, 1e20, 0, 0]).inverse().a),
    determinantInsideSinglePrecisionRangeInverts: D([1e-18, 0, 0, 1e-18, 0, 0]).inverse().a === 1e-18 * (1 / (1e-18 * 1e-18)),
  };
  const failures = Object.entries(checks).filter(([, ok]) => !ok).map(([name]) => name);
  return failures.length === 0 || failures;
})()
