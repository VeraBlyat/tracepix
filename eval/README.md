# TracePix evaluation harness

These tools score TracePix SVG output against the 12 PixTrace reference drawings in
`site/examples/`. They need only Node (v18 or later; tested on v26). The dependencies (`sharp`,
`@resvg/resvg-js`) are installed in `eval/node_modules`.

```
cd tracepix/eval
npm install                      # once
node compare.mjs --ours <dir-of-our-svgs> [--out <report-dir>]
```

From `tracepix/`, `node eval/compare.mjs --ours out/svg` works the same way. `--ours` is resolved from
the current directory. The default `--out` is `eval/reports/<basename of --ours>`.

## Files

| file | purpose |
| --- | --- |
| `examples.map.json` | The example list: `id`, `caption`, `photo`, `reference` (paths relative to this file), and `detailed`/`cutout` flags (the PixTrace settings used), plus a note. |
| `compare.mjs` | The scorer and contact-sheet generator. |
| `make-baseline.mjs` | Runs the old non-AI edge engine (`server/scripts/convert.js`) on all 12 photos with each example's flags and writes `baseline/<id>.svg`. It works on copies of the photos, so `site/` is never written. |
| `analyze-refs.mjs` | Collects the reference style statistics and renders (`reference-renders/`), used by `reference-style.md`. |
| `reference-style.md` | Analysis of the reference style and the **target spec** for the pipeline. |
| `lib/svg.mjs` | A dependency-free SVG reader. It handles `path`/`line`/`polyline`/`polygon`/`rect`/`circle`/`ellipse`, nested `g` with transforms and inherited styles, `M L H V C S Q T A Z` (relative and absolute), and flattening. |
| `lib/raster.mjs` | 1-px line rasteriser, exact Euclidean distance transform, and overlay helpers. |

## Naming our output

Put one SVG per example in a directory and name it `<id>.svg`, for example `rocking-chair.svg`. The
reference file stem (`20261015-2234-pixtrace-rocking-chair`) and the photo stem are also accepted.
Missing examples are reported as `missing` with F1 = 0. They are left out of `mean` but counted in
`meanF1IncludingMissing`. Use `--ids a,b` to score a subset.

## Method

1. The canvas has the reference's aspect, with its long side set by `--size` (default 1000 px).
2. Both SVGs are flattened to polylines. Every visible element is drawn, including the
   `subject-outline` silhouette, as **1-px black lines on white**. Stroke widths and fills are
   ignored, so only geometry counts.
3. The reference is mapped from its viewBox. Ours is **fitted and centred** from its own viewBox,
   so a different size is fine. A different aspect ratio is letterboxed and will score lower: use the photo's aspect, as the target spec requires. `aspectMismatch` in the report flags it.
4. Exact Euclidean distance transforms of both ink maps give the metrics. The tolerance `tol` is
   `--tol` × the canvas diagonal (default 0.01, about 12 px at 1000 px).

| metric | meaning | target |
| --- | --- | --- |
| `precision` | share of our ink within `tol` of reference ink | 1 |
| `recall` | share of reference ink within `tol` of our ink | 1 |
| `f1` | harmonic mean, at the 1 % tolerance | 1 |
| `f1@0.5%`, `f1@0.25%` | F1 at stricter tolerances. **Use these when tuning:** at 1 % the dense references (lindaraja, pagoda trees) saturate, because almost any line is near some reference line. | 1 |
| `chamferOursToRef`, `chamferRefToOurs` | mean distance in px each way; the `…PctDiag` versions give it as % of the diagonal | 0 |
| `inkRatio` | our ink pixels ÷ reference ink pixels (a density match) | 1 |
| `pathRatio` | our drawable elements ÷ reference elements | ≈1 |
| `strokeRatio` | like `pathRatio`, but counting strokes after chaining consecutive paths that continue one another. The reference splits strokes at every junction, so this is fairer when we write long polylines. | ≈1 |
| `noise` | texture noise: share of our ink with **no** reference ink within `tol` (= 1 − precision) | 0 |
| `noiseFar` | the same at 3 × `tol`. It ignores small misregistration and isolates invented texture or background strokes. | 0 |

The summary has per-example rows, the arithmetic `mean`, the geometric mean of the ratios
(`geoMean`), and means by group (`detailed`/`normal`, `cutout`/`full`).

Outputs in `<out>/`:
* `report.json`: settings, summary and per-example metrics.
* `summary.md`: a markdown table.
* `index.html`: a contact sheet with photo | reference | ours | overlay per example. In the overlay, the reference is
  **blue**, ours is **red** and pixels in both are **purple**. Thumbnails thicken lines by 1 px except on
  dense references. Click an overlay to open it at full size.

## Sanity checks (both pass)

```
npm run self-check   # compares the references with themselves -> F1 = 1.000 on all 12 (reports/self)
npm run baseline     # regenerates baseline/ with the old engine and scores it (reports/baseline)
```

A test where an SVG was scaled by 0.5 inside a `<g transform>` with a 1200×1200 viewBox also scores
F1 = 1.000, so the fit and transform handling is invariant to scale.

## Baseline: the old edge engine (number to beat)

`server/scripts/convert.js` was run with each example's flags. In cutout mode it fell back to full-frame tracing on
ca-doro, minoan-jug and street-style.

| id | F1 | F1@0.5% | F1@0.25% | P | R | ink | paths | noise | noiseFar |
|---|---|---|---|---|---|---|---|---|---|
| ikebana-arrangement | 0.924 | 0.835 | 0.745 | 0.987 | 0.869 | 0.49 | 0.15 | 0.013 | 0.000 |
| rocking-chair | 0.971 | 0.944 | 0.908 | 0.975 | 0.967 | 0.76 | 0.22 | 0.025 | 0.000 |
| vintage-daffodils | 0.682 | 0.546 | 0.432 | 0.979 | 0.523 | 0.37 | 0.51 | 0.021 | 0.000 |
| elderly-pedestrian | 0.548 | 0.445 | 0.354 | 0.494 | 0.614 | 0.94 | 0.64 | 0.505 | 0.415 |
| ca-doro | 0.917 | 0.856 | 0.756 | 0.856 | 0.988 | 0.91 | 0.54 | 0.144 | 0.094 |
| minoan-jug | 0.900 | 0.885 | 0.841 | 0.819 | 1.000 | 1.02 | 1.00 | 0.181 | 0.152 |
| goose-pagoda | 0.716 | 0.583 | 0.442 | 1.000 | 0.557 | 0.14 | 0.05 | 0.000 | 0.000 |
| english-oak | 0.956 | 0.852 | 0.705 | 0.939 | 0.974 | 0.83 | 0.57 | 0.061 | 0.045 |
| apatura-ilia | 0.945 | 0.849 | 0.680 | 0.976 | 0.917 | 0.80 | 1.48 | 0.024 | 0.002 |
| street-style | 0.527 | 0.464 | 0.387 | 0.359 | 0.987 | 2.92 | 2.11 | 0.640 | 0.546 |
| eilean-donan | 0.766 | 0.648 | 0.521 | 0.724 | 0.813 | 1.32 | 0.97 | 0.276 | 0.066 |
| lindaraja-mirador | 0.993 | 0.956 | 0.872 | 0.994 | 0.992 | 0.55 | 0.28 | 0.006 | 0.000 |
| **mean** | **0.820** | **0.738** | **0.637** | **0.842** | **0.850** | 0.92 (geo 0.73) | 0.71 (geo 0.48) | **0.158** | **0.110** |

How to read it: the 1 % F1 is lenient. Simple, clean subjects (chair, ikebana) score above 0.9
because both drawings follow the same photo edges, and the dense lindaraja reference saturates.
The engine loses where PixTrace *interprets* the image: hallucinated interior detail it cannot
see (daffodil petal ribs, pagoda trees, so low recall), background it cannot cut out (street style,
pedestrian, so high `noiseFar`), and texture or water (eilean-donan). For tuning, the most useful numbers are
**mean `f1@0.5%` = 0.738**, **`f1@0.25%` = 0.637** and **`noiseFar` = 0.110**.

## Regenerating the reference analysis

```
node analyze-refs.mjs       # writes reference-renders/*.png and stats.json
```
