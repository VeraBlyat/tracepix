# PixTrace reference style analysis

Source: the 12 photo/drawing pairs in `site/examples/` (list in `site/examples.json`; the
13th entry, San Miniato, is the hero card and has no files). Numbers below come from
`node analyze-refs.mjs`, which writes `reference-renders/stats.json` (full per-example data)
and, per example, `<id>-ref.png` (drawing), `<id>-pair.png` (photo | drawing) and
`<id>-onphoto.png` (drawing in red over the dimmed photo). I looked at all of these renders to write the qualitative notes.

## 1. SVG structure (identical across all 12 files)

The files are written by **svgwrite** (`baseProfile="full"`, `xmlns:ev`, `xmlns:xlink`,
`<?xml version="1.0" ?>`). Path data is **svgpathtools**-style (`M x,y L x,y C ...`, comma
inside a pair, space between pairs, coordinates that are float32 values printed as doubles, such as
`618.2330017089844`).

| item | value |
| --- | --- |
| canvas | long side **2400** user units; short side = `round(2400 × photo aspect)` (e.g. 1805×2400, 2400×1600). `width`, `height` and `viewBox="0 0 W H"` agree, written with `.0`. Every drawing has exactly the photo's aspect ratio (checked for all 12). |
| order | `<svg>` → (cutout only) `<g id="subject-outline">` with **one** `<path>` → `<defs/>` → one flat list of `<path>` elements, **not grouped** (no `id="lines"` group, no ids). |
| subject outline | `fill="white" fill-rule="evenodd" stroke="black" stroke-width="4"`, caps/joins unset. **Integer** coordinates, only `M L Z`, every subpath closed. 1–98 subpaths: the main silhouette, separate islands, and holes (chair: 19, oak crown: 98 sky gaps, ikebana: 11). 127–4251 segments. It is a polygon traced from a mask (marching squares and simplification), not a curve fit. |
| strokes | each `<path>` has `fill="none" stroke="black" stroke-width="1.2"` (the pagoda, the oldest file from 3 Oct, uses `1`). No `stroke-linecap` or `stroke-linejoin`, so the SVG defaults (butt/miter) apply. Only **`M`, `L`, `C`**, one subpath per path, **never closed** (no `Z`, even for loops). |
| path granularity | one `<path>` per junction-to-junction run of a skeleton graph. Consecutive paths usually continue each other (each starts exactly where the previous one ended): 26114 paths form 15130 chains in lindaraja, and 142 paths form 90 in the chair. Mean 1.1–2.1 segments per path, median 1, p90 1–5, max 18. |
| cutout/lines relation | the thin strokes **also trace the silhouette**: 95–100 % of the outline lies within 3 px (at 1000 px) of a 1.2 stroke. The 4-px outline is a second, simplified copy drawn underneath. All strokes lie inside the outline's bounding box, so there is no background ink at all. |

## 2. Path statistics (stroke layer; outline layer separate)

D = detailed, C = cutout. Lengths are in user units of the 2400 canvas. "Short" means a path shorter
than 0.5 % of the diagonal (about 15 units). "Total length" is the summed stroke length divided by the
canvas diagonal. "ink %" is the share of the canvas covered by 1-px strokes at 800 px wide. "reg." is the mean distance (px at 800 wide) from drawing
ink to the photo's Sobel edges at identity alignment. The mirrored control (drawing flipped)
is shown in brackets.

| id | D | C | canvas | outline subpaths / segs | line paths | chains | seg/path mean (p90) | median len (% diag) | straight segs % count (by length) | short | total length (diag) | ink % | reg. (mirror) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| ikebana-arrangement | Y | Y | 2385x2400 | 11 / 1013 | 705 | 444 | 1.58 (3) | 39 (1.15) | 46 (18) | 28% | 14.1 | 2.8 | 0.3 (10.8) |
| rocking-chair |  | Y | 2400x2400 | 19 / 392 | 142 | 90 | 2.01 (5) | 151 (4.44) | 51 (29) | 13% | 9.1 | 1.7 | 0.05 (9.9) |
| vintage-daffodils | Y | Y | 1805x2400 | 7 / 468 | 357 | 230 | 2.10 (4) | 89 (2.96) | 46 (14) | 18% | 20.5 | 3.6 | 2.7 (12.4) |
| elderly-pedestrian |  | Y | 1934x2400 | 3 / 233 | 254 | 159 | 1.91 (4) | 42 (1.37) | 44 (14) | 30% | 8.2 | 1.5 | 3.0 (9.9) |
| ca-doro |  | Y | 2400x2316 | 5 / 1407 | 3107 | 1482 | 1.39 (2) | 29 (0.87) | 57 (53) | 34% | 52.2 | 9.8 | 2.4 (5.2) |
| minoan-jug | Y | Y | 1808x2400 | 2 / 127 | 1262 | 935 | 1.62 (3) | 64 (2.14) | 49 (21) | 16% | 35.5 | 6.1 | 1.1 (5.3) |
| goose-pagoda | Y |  | 2400x1800 | – | 10740 | 7013 | 1.09 (1) | 9 (0.29) | 72 (55) | 69% | 74.0 | 16.6 | 6.9 (14.8) |
| english-oak | Y | Y | 2136x2400 | 98 / 4251 | 4216 | 1490 | 1.26 (2) | 13 (0.40) | 47 (23) | 62% | 25.7 | 4.8 | 1.1 (7.0) |
| apatura-ilia | Y | Y | 2400x1600 | 1 / 203 | 392 | 276 | 2.06 (4) | 56 (1.95) | 44 (14) | 22% | 13.6 | 3.5 | 3.6 (10.7) |
| street-style |  | Y | 1960x2400 | 1 / 231 | 214 | 140 | 1.79 (4) | 52 (1.68) | 39 (13) | 24% | 6.3 | 1.1 | 0.5 (4.5) |
| eilean-donan |  |  | 2400x1600 | – | 591 | 296 | 1.59 (3) | 24 (0.82) | 55 (45) | 31% | 13.5 | 3.3 | 4.6 (10.9) |
| lindaraja-mirador | Y |  | 1743x2400 | – | 26114 | 15130 | 1.13 (2) | 9 (0.31) | 63 (37) | 67% | 149.1 | 25.2 | 4.3 (4.6) |

Observations:

* **Curves dominate by length.** Organic subjects have 39–51 % straight segments by count but only 13–29 % by length. Long strokes are smooth cubic Béziers, and straight `L` pieces are mostly short joins. Architecture is straighter: 37–55 % by length.
* **Open strokes only.** Closed shapes such as windows and leaves are drawn as several open runs that meet at junctions.
* **Short "detail" strokes** (under 0.5 % of the diagonal, about 12 px on a 2400 canvas) make up 13–34 % of paths in normal and object drawings, and 62–69 % in dense scenes (pagoda, oak, lindaraja). They are mostly skeleton spurs and junction stubs, plus tiny glyphs in ornament.
* **Density varies about 25× with the subject**, not only with the flag: total stroke length is 6–9 diagonals for people and simple objects, 14–35 for plants and decorated objects, 52 for the Ca' d'Oro facade (normal mode), and 74–149 for detailed full-frame architecture.

## 3. How the drawing relates to the photo

* **Registration is pixel-exact (1:1) with the mirrored photo.** The canvas equals the photo scaled to 2400 on the long side. A search over ±4 % scale and ±16 px shift kept the identity transform as the best fit for 11/12 examples. For the pagoda, the shift improved the score only from 6.9 to 6.3 px, because its trees are redrawn rather than traced. The overlays (`*-onphoto.png`) show edges sitting on photo edges, and the chair and ikebana sit within 0.05–0.3 px. The "Photo cropped" and "edit" notes refer to the photos as published; the crop is already applied to the mirrored files. No example in this set is perspective-corrected. San Miniato, the only straightened one, has no files. **Conclusion:** the drawing is a redraw *in place*, not a new composition, so pixel-based comparison is valid.
* **Kept:** silhouettes, part boundaries, folds and seams in clothing, facial features (eyes, nose, mouth and wrinkles drawn as single lines), architectural members (cornices, mouldings, window frames, balusters, column shafts and capitals), structural lines such as brick courses and roof tiers, painted motifs on objects (every leaf on the Minoan jug), leaf veins and petal ribs.
* **Dropped:** shading, cast shadows, highlights and reflections (the ikebana's table reflection, the Ca' d'Oro canal); colour-only boundaries; material texture (rush seat weave, knitted sweater, plaid cap, marble veining, stone and roughcast, bark); printed text (the "1981 – Daffodils" caption); small accessories (earring, bag monogram, cane decoration); sky and clouds; and in cutout mode, the whole background.
* **Invented or stylised, which shows it is generative and not edge tracing:** leaf veins on the ikebana leaves and petal ribs on the daffodils, drawn as evenly spaced parallel or fanned strokes that are cleaner than the photo; the pagoda's conifers drawn as needle-cluster starbursts and its brickwork as regular coursing; the Lindaraja tile field redrawn as a clean geometric pattern; the Eilean Donan water as **a few long horizontal ruled lines** plus the reflection outline, and its mountains as a few contour and ridge lines. These parallel strokes are the only hatching-like marks. There is **no tonal hatching or cross-hatching**: shade is never rendered.
* **Normal vs detailed:** the flag adds interior detail within the subject (veins, ribs, ornament, foliage clusters) and roughly doubles to quintuples the stroke length. Normal-mode drawings keep the main part lines and the important folds only (chair, pedestrian, street style: 6–9 diagonals). Normal mode is not sparse in a busy subject, though: the Ca' d'Oro facade reaches 52 diagonals.
* **Cutout vs full:** cutout adds the 4-wide white-filled `subject-outline` silhouette (with holes) and suppresses all ink outside it. The silhouette also covers neighbouring structure that touches the subject: the Ca' d'Oro outline includes a sliver of the adjacent building and reaches the left edge. Full-frame drawings run edge to edge, with lines clipped at the canvas border.
* Cutout outlines in tree crowns (oak) produce many small closed holes. These read as heavy black blobs, the only place where the 4-wide stroke dominates.

## 4. Target spec for the TracePix pipeline

**Canvas and file**
* Long side **2400**, short side `round(2400 × photo aspect)`. `width`, `height` and `viewBox="0 0 W H"` are equal. The photo maps 1:1 onto the canvas: no crop, no margin, no re-composition. Any straightening is done to the photo before drawing.
* Element order: `<g id="subject-outline">` (cutout only), then `<defs/>`, then flat `<path>`s. Use absolute `M`/`L`/`C` only, one open subpath per path, split at skeleton junctions, consecutive paths chained end to start. (The DXF exporter maps the outline group to the `CUTOUT_OUTLINE` layer.)

**Line weight**
* Strokes: `stroke-width="1.2"` (0.05 % of the long side), black, `fill="none"`, default caps and joins. The weight is uniform: no tapering and no weight hierarchy inside the stroke layer.
* Cutout outline: one path, `stroke-width="4"`, `fill="white"`, `fill-rule="evenodd"`, integer polygon coordinates with `Z`, holes as subpaths. Also draw the silhouette as ordinary 1.2 strokes.

**Density (total stroke length ÷ canvas diagonal)**
* Normal, single subject (person or object): about **6–10**. Ink coverage at 800 px wide: 1–2 %.
* Detailed object or plant: about **14–35**, 3–6 % ink.
* Busy architecture or full scene: normal about 13–50, detailed about 75–150 (10–25 % ink).
* Median path length: 1–4 % of the diagonal for simple subjects, 0.3–0.9 % for dense ones. Keep short spurs under about 30 % of paths, except in ornament.

**What to omit**
* Shading, shadows, reflections, highlights, gradients and colour-only edges.
* Surface textures (fabric weave, knit, wood grain, stone, marble, bark, grass, water ripples, clouds and sky), text and logos.
* In cutout mode, everything outside the mask.
* Never emit the speckle or noise strokes an edge detector makes on textures. Every stroke should be a semantic contour.

**What to keep or add**
* Closed silhouettes and part boundaries, drawn with smooth Béziers.
* Main folds and seams, facial features as a few clean lines, architectural members and repeated elements (windows, balusters, tiers) drawn regularly.
* In detailed mode, interior structure lines (veins, ribs, painted motifs, ornament). Foliage and water become a few stylised strokes (clusters, horizontal water lines), never traced texture.

**Outline handling**
* The mask comes from IS-Net. Trace it with marching squares, simplify to integer coordinates, and keep holes and islands, including small ones. Drop specks below a few pixels.
* Clip the line art to the (slightly dilated) mask.

**Evaluation**
* `compare.mjs` scores against these references. With the drawing registered 1:1, the goal is high `f1@0.5%`, an ink ratio near 1, and `noiseFar` near 0.
