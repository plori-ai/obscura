# Downstream patches

- SVG text honors inherited tabular digits and splits shaping runs where the OpenType `tnum` setting changes.
- SVG text includes trailing CSS tracking in an anchored chunk. Glyph positions, character ranges, and bounding boxes use the tracked advances. Negative tracking retains glyphs and permits backwards pen movement.
- Text shaping splits at spacing and font changes. Nonzero letter spacing disables optional common and contextual ligatures.
- SVG text lengths are applied to the character ranges of the owning elements before anchoring. Spacing adjustments change placement. Glyph scaling adjusts advances, outlines, and interior relative offsets.
- Default whitespace retains an interior separator at a nested span boundary when the adjacent node has no separator.
- SVG text shapes directional spans in their selected faces and rebuilds only missing glyph clusters with fallback faces. Adjacent missing clusters using the same face are shaped together, preserving joining and ligatures. The fallback resolver receives the requested font properties so it can check the family list before installed character fallback.
- An embedding CSS box can own the outer SVG's transform. The inline raster keeps source attributes available to selectors and clears the resolved outer transform before constructing the SVG tree.
- Earlier declarations in the SVG author cascade retain priority over later normal declarations only when they are important. Later important declarations follow selector specificity and source order.
- Nested SVG viewport groups carry the viewport position, viewBox map and overflow clip. Their surrounding element group carries the authored transform and effects once.
- The optional stroke outline resolver supplies grid-fitted glyph paths at the device size. The text converter derives that size from the resolved SVG and embedding transforms, then maps the outline back to SVG user units for both fill and stroke. Each span uses its inherited rendering mode. Geometric precision and outlines above the strike cache limit use the font-unit path. Shaping and text advances use the original layout metrics.
- An id that several elements share names the first of them in document order. A paint reference to an element that is not a paint server uses the fallback paint.
