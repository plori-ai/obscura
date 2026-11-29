# Bundled font provenance

The renderer compiles the Liberation faces, `dejavu-sans.ttf`,
`dejavu-sans-bold.ttf` and `noto-color-emoji.ttf` into the executable
(`src/inline.rs`). The two DejaVu oblique faces are not referenced by any
code and are not compiled into the executable. Every file below is
byte-identical to the source file named, so the SHA-256 values can be checked
against those sources. Release archives carry these licence texts in
`THIRD-PARTY-LICENSES`.

## Liberation Sans, Serif and Mono

- Upstream: https://github.com/liberationfonts/liberation-fonts
- Version: 2.1.5
- Archive: https://github.com/liberationfonts/liberation-fonts/files/7261482/liberation-fonts-ttf-2.1.5.tar.gz
- Archive SHA-256: `7191c669bf38899f73a2094ed00f7b800553364f90e2637010a69c0e268f25d0`
  (upstream publishes no checksum; the Homebrew cask `font-liberation` records
  the same value)
- License: SIL Open Font License 1.1, with Reserved Font Names "Arimo",
  "Tinos", "Cousine" and "Liberation". The upstream `LICENSE` is included
  unchanged as `LICENSE-LIBERATION.txt` and the upstream `AUTHORS` as
  `AUTHORS-LIBERATION.txt`. The files are not modified, so the reserved names
  are used only by the original fonts, as the license allows.
- Upstream describes the faces as metric-compatible with Arial, Times New
  Roman and Courier New. Compared with the 1.07.4 files used before, the
  hhea vertical metrics and the advance widths of printable ASCII are
  unchanged; U+00B7 is wider, U+2011 is no longer mapped, and Liberation
  Sans adds a kerning pair for "11".

| File | Upstream file | SHA-256 |
| --- | --- | --- |
| `liberation-sans.ttf` | `LiberationSans-Regular.ttf` | `76d04c18ea243f426b7de1f3ad208e927008f961dc5945e5aad352d0dfde8ee8` |
| `liberation-sans-bold.ttf` | `LiberationSans-Bold.ttf` | `788abee4c806d660e8aee46689dd8540cd4bb98da03dcc9d171ce3efd99a9173` |
| `liberation-sans-oblique.ttf` | `LiberationSans-Italic.ttf` | `e5bae5c4cde31f22142753855f4f8fb86da6ff39955ed3c0a11248b0d16948b0` |
| `liberation-sans-boldoblique.ttf` | `LiberationSans-BoldItalic.ttf` | `698da70fc191cc5f33ad4d6d3fe830fe4624b898ea2e3169955928b7c491f1ee` |
| `liberation-serif.ttf` | `LiberationSerif-Regular.ttf` | `058ea80864aef09a23f45cbec2bb5400bc3dfbdea01c3f10538a21fcb497fb74` |
| `liberation-serif-bold.ttf` | `LiberationSerif-Bold.ttf` | `d754ba427cfe0bca54ae052384baa8f842da5bd6550ad4da024ac441e7a7d5ce` |
| `liberation-serif-oblique.ttf` | `LiberationSerif-Italic.ttf` | `0e3dea9f8d613e006ccfa62201f33e265d19167bd0907725c3e145368b04fc2e` |
| `liberation-serif-boldoblique.ttf` | `LiberationSerif-BoldItalic.ttf` | `f17db8af71e24d2066b587546021d4f0b296be389512b658dec3c09affeb11a7` |
| `liberation-mono.ttf` | `LiberationMono-Regular.ttf` | `f2b83c763e8afd21709333370bed4774337fae82267937e2b5aea7e2fbd922c1` |
| `liberation-mono-bold.ttf` | `LiberationMono-Bold.ttf` | `bd62a0672d0b9b6710b01df434c80ad54fa5f0835207eb7b17b7a761463067bb` |
| `liberation-mono-oblique.ttf` | `LiberationMono-Italic.ttf` | `605c01c711b44480a7508d349dfbf3264e81fa43d69e61cfa7d10b86e764c4d1` |
| `liberation-mono-boldoblique.ttf` | `LiberationMono-BoldItalic.ttf` | `79451f3c09fe25116098853b7a2ca6e2436220ccc11af022979adbcf195be130` |

## DejaVu Sans

- Upstream: https://github.com/dejavu-fonts/dejavu-fonts
- License: Bitstream Vera Fonts license and Arev Fonts license, with DejaVu
  changes in the public domain. The upstream `LICENSE` of release 2.37 is
  included unchanged as `LICENSE-DEJAVU.txt`; the license text in each font's
  name table is the same.

| File | Version | Source | SHA-256 |
| --- | --- | --- | --- |
| `dejavu-sans.ttf` | 2.37 | `DejaVuSans.ttf` from the Ubuntu package `fonts-dejavu-core_2.37-2build1_all.deb`, a build of the upstream 2.37 sources | `690243adfefe0ce154b547db6205794bd30ac4277275179517a90994f4980648` |
| `dejavu-sans-bold.ttf` | 2.37 | `DejaVuSans-Bold.ttf` from the Debian package `fonts-dejavu-core_2.37-8_all.deb`, a build of the upstream 2.37 sources | `5c1247acef7f2b8522a31742c76d6adcb5569bacc0be7ceaa4dc39dd252ce895` |
| `dejavu-sans-oblique.ttf` | 2.35 | `DejaVuSans-Oblique.ttf` from the upstream release archive `dejavu-fonts-ttf-2.35.tar.bz2` | `ccdf74b350f11fd3dd5774de50e5e6346a1a5da1f5b7d5fb83590665e97a5213` |
| `dejavu-sans-boldoblique.ttf` | 2.35 | `DejaVuSans-BoldOblique.ttf` from the same archive | `6edf0283160186af451cbee71e7b845f2e4cabf264bb992ce668c83c25465e6f` |

## Noto Color Emoji

- File: `noto-color-emoji.ttf`
- Upstream: `googlefonts/noto-emoji`
- Version: 2.051 (Unicode 17.0)
- Commit: `8998f5dd683424a73e2314a8c1f1e359c19e8742` (file `fonts/NotoColorEmoji.ttf`)
- SHA-256: `72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b`
- License: SIL Open Font License 1.1, included in `LICENSE-NOTO-COLOR-EMOJI.txt`
  (the upstream `fonts/LICENSE` at that commit, unchanged)

## Data tables

These are not fonts; their notices live here because the tables are compiled
into the renderer.

- `LICENSE-UNICODE-DELIMITERS.txt`: locale quotation delimiters from ICU and
  Unicode CLDR.
- `LICENSE-W3C-COUNTER-STYLES.txt`: predefined counter styles from CSS Counter
  Styles Level 3.
