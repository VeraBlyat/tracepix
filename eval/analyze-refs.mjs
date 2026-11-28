// Measures structure and path statistics of every reference SVG, checks how it
// registers against its photo, and renders review images.
//   node analyze-refs.mjs [--out reference-renders]
// Writes <out>/<id>-ref.png, <id>-pair.png (photo | drawing), <id>-onphoto.png
// (drawing in red over the dimmed photo) and <out>/stats.json.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';
import { Resvg } from '@resvg/resvg-js';
import { readSvg, toPolylines, segLength, segIsStraight, dist } from './lib/svg.mjs';
import { rasterize, fitTransform, distanceTransform, countInk } from './lib/raster.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const OUT = path.resolve(HERE, args.includes('--out') ? args[args.indexOf('--out') + 1] : 'reference-renders');
fs.mkdirSync(OUT, { recursive: true });
const map = JSON.parse(fs.readFileSync(path.join(HERE, 'examples.map.json'), 'utf8'));
const R = (p) => path.resolve(HERE, p);

const pct = (arr, q) => { if (!arr.length) return 0; const s = [...arr].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(q * (s.length - 1) + 0.5))]; };
const mean = (a) => (a.length ? a.reduce((x, y) => x + y, 0) / a.length : 0);
const r2 = (x) => Math.round(x * 100) / 100;

function layerStats(els, diag) {
  const segCounts = [], lens = [], subCounts = [];
  let segs = 0, straight = 0, straightLen = 0, totalLen = 0, closed = 0, open = 0, cmds = {};
  const segTypes = {};
  for (const el of els) {
    subCounts.push(el.subpaths.length);
    let elLen = 0, elSegs = 0;
    for (const s of el.subpaths) {
      for (const c of s.cmds) cmds[c] = (cmds[c] || 0) + 1;
      s.closed ? closed++ : open++;
      for (const g of s.segs) {
        const L = segLength(g);
        segTypes[g.t] = (segTypes[g.t] || 0) + 1;
        segs++; elSegs++; elLen += L; totalLen += L;
        if (segIsStraight(g, 0.5)) { straight++; straightLen += L; }
      }
    }
    segCounts.push(elSegs); lens.push(elLen);
  }
  const short = lens.filter((l) => l < 0.005 * diag).length;
  return {
    paths: els.length,
    subpaths: closed + open,
    closedSubpaths: closed, openSubpaths: open,
    segments: segs, segTypes,
    commandsUsed: Object.keys(cmds).sort(),
    segsPerPath: { mean: r2(mean(segCounts)), median: pct(segCounts, 0.5), p90: pct(segCounts, 0.9), max: Math.max(0, ...segCounts) },
    subpathsPerPath: { mean: r2(mean(subCounts)), max: Math.max(0, ...subCounts) },
    pathLength: { p10: r2(pct(lens, 0.1)), median: r2(pct(lens, 0.5)), p90: r2(pct(lens, 0.9)), max: r2(Math.max(0, ...lens)), mean: r2(mean(lens)) },
    pathLengthPctDiag: { median: r2((100 * pct(lens, 0.5)) / diag), p90: r2((100 * pct(lens, 0.9)) / diag) },
    straightShareByCount: r2(segs ? straight / segs : 0),
    straightShareByLength: r2(totalLen ? straightLen / totalLen : 0),
    shortPathsUnder0p5pctDiag: short, shortShare: r2(els.length ? short / els.length : 0),
    totalLength: Math.round(totalLen), totalLengthInDiagonals: r2(totalLen / diag),
  };
}

// Chain path elements whose start equals the previous element's end (the reference
// writes one <path> per junction-to-junction run, consecutively).
function chainCount(els) {
  let chains = 0, prevEnd = null;
  for (const el of els) {
    const s0 = el.subpaths[0];
    if (!s0) continue;
    const last = el.subpaths[el.subpaths.length - 1];
    const end = last.segs.length ? last.segs[last.segs.length - 1].p1 : last.start;
    if (!(prevEnd && dist(prevEnd, s0.start) < 0.01 && el.subpaths.length === 1)) chains++;
    prevEnd = end;
  }
  return chains;
}

function valueCounts(els, key) {
  const c = {};
  for (const el of els) { const v = el.style[key] ?? '(unset)'; c[v] = (c[v] || 0) + 1; }
  return c;
}

async function photoEdges(photo, W, H) {
  const { data } = await sharp(photo).resize(W, H, { fit: 'fill' }).greyscale().blur(1.2).raw().toBuffer({ resolveWithObject: true });
  const mag = new Float32Array(W * H);
  for (let y = 1; y < H - 1; y++) for (let x = 1; x < W - 1; x++) {
    const i = y * W + x, p = (dx, dy) => data[i + dy * W + dx];
    const gx = p(1, -1) + 2 * p(1, 0) + p(1, 1) - p(-1, -1) - 2 * p(-1, 0) - p(-1, 1);
    const gy = p(-1, 1) + 2 * p(0, 1) + p(1, 1) - p(-1, -1) - 2 * p(0, -1) - p(1, -1);
    mag[i] = Math.hypot(gx, gy);
  }
  const thr = pct(Array.from(mag.filter((_, i) => i % 7 === 0)), 0.88);
  const ink = new Uint8Array(W * H);
  for (let i = 0; i < W * H; i++) ink[i] = mag[i] > thr ? 1 : 0;
  return ink;
}

const summary = [];
for (const ex of map.examples) {
  const svgText = fs.readFileSync(R(ex.reference), 'utf8');
  const doc = readSvg(svgText);
  const [, , vw, vh] = doc.viewBox;
  const diag = Math.hypot(vw, vh);
  const isOutline = (el) => el.groupIds.some((g) => /outline/i.test(g));
  const outline = doc.elements.filter(isOutline);
  const lines = doc.elements.filter((e) => !isOutline(e));

  // geometry bbox
  const bbox = (els) => {
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const pl of toPolylines({ elements: els }, { step: 8 })) for (const [x, y] of pl) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
    return isFinite(x0) ? [r2(x0 / vw), r2(y0 / vh), r2(x1 / vw), r2(y1 / vh)] : null;
  };

  // registration: chamfer from drawing ink to photo edges, identity vs best small similarity
  const W = 800, H = Math.round((800 * vh) / vw);
  const ft = fitTransform(doc.viewBox, W, H);
  const ink = rasterize(toPolylines({ elements: lines.length ? lines : doc.elements }), W, H, ft.map);
  const edges = await photoEdges(R(ex.photo), W, H);
  const dt = distanceTransform(edges, W, H);
  const pts = [];
  for (let i = 0; i < W * H; i++) if (ink[i]) pts.push(i % W, (i / W) | 0);
  const cham = (s, dx, dy) => {
    let sum = 0, n = 0;
    for (let k = 0; k < pts.length; k += 2 * 3) {
      const x = Math.round((pts[k] - W / 2) * s + W / 2 + dx), y = Math.round((pts[k + 1] - H / 2) * s + H / 2 + dy);
      if (x < 0 || y < 0 || x >= W || y >= H) continue;
      sum += Math.min(dt[y * W + x], 30); n++;
    }
    return n ? sum / n : 99;
  };
  const id0 = cham(1, 0, 0);
  let best = { s: 1, dx: 0, dy: 0, c: id0 };
  for (const s of [0.96, 0.98, 1, 1.02, 1.04]) for (let dx = -16; dx <= 16; dx += 4) for (let dy = -16; dy <= 16; dy += 4) {
    const c = cham(s, dx, dy); if (c < best.c) best = { s, dx, dy, c };
  }
  // random-alignment control: drawing mirrored left-right
  const mir = (() => { let sum = 0, n = 0; for (let k = 0; k < pts.length; k += 6) { const x = W - 1 - pts[k], y = pts[k + 1]; sum += Math.min(dt[y * W + x], 30); n++; } return n ? sum / n : 99; })();

  const info = {
    id: ex.id, caption: ex.caption, detailed: ex.detailed, cutout: ex.cutout, note: ex.note,
    fileBytes: Buffer.byteLength(svgText),
    width: doc.width, height: doc.height, viewBox: doc.viewBox,
    rootAttrs: Object.keys(doc.rootAttrs),
    groups: doc.groups.map((g) => ({ id: g.id, attrs: Object.keys(g.attrs) })),
    tagCounts: doc.tagCounts,
    hasDefs: /<defs\s*\/>/.test(svgText),
    integerCoordsInOutline: outline.length ? !/\d\.\d/.test(outline.map((e) => e.attrs.d).join(' ')) : null,
    outline: outline.length ? {
      stroke: valueCounts(outline, 'stroke'), strokeWidth: valueCounts(outline, 'stroke-width'), fill: valueCounts(outline, 'fill'),
      fillRule: valueCounts(outline, 'fill-rule'), cap: valueCounts(outline, 'stroke-linecap'), join: valueCounts(outline, 'stroke-linejoin'),
      bboxFrac: bbox(outline), ...layerStats(outline, diag),
    } : null,
    lines: {
      stroke: valueCounts(lines, 'stroke'), strokeWidth: valueCounts(lines, 'stroke-width'), fill: valueCounts(lines, 'fill'),
      cap: valueCounts(lines, 'stroke-linecap'), join: valueCounts(lines, 'stroke-linejoin'),
      bboxFrac: bbox(lines), chains: chainCount(lines), ...layerStats(lines, diag),
    },
    inkPixelShareAt800: r2((100 * countInk(ink)) / (W * H)),
    registration: { chamferToPhotoEdgesIdentity: r2(id0), best: { scale: best.s, dx: best.dx, dy: best.dy, chamfer: r2(best.c) }, mirroredControl: r2(mir), unitPx: '800-px-wide canvas' },
  };
  summary.push(info);

  // renders
  const refPng = new Resvg(svgText, { fitTo: { mode: 'width', value: 1000 }, background: 'white' }).render().asPng();
  fs.writeFileSync(path.join(OUT, `${ex.id}-ref.png`), refPng);
  const meta = await sharp(refPng).metadata();
  const photoBuf = await sharp(R(ex.photo)).resize(meta.width, meta.height, { fit: 'fill' }).png().toBuffer();
  await sharp({ create: { width: meta.width * 2 + 20, height: meta.height, channels: 3, background: 'white' } })
    .composite([{ input: photoBuf, left: 0, top: 0 }, { input: refPng, left: meta.width + 20, top: 0 }])
    .png().toFile(path.join(OUT, `${ex.id}-pair.png`));
  // overlay in red over dimmed photo
  const redSvg = svgText.replace(/stroke="black"/g, 'stroke="red"').replace(/fill="white"/g, 'fill="none"');
  const red = new Resvg(redSvg, { fitTo: { mode: 'width', value: 1000 } }).render().asPng();
  await sharp(R(ex.photo)).resize(meta.width, meta.height, { fit: 'fill' }).modulate({ brightness: 1.25, saturation: 0.2 }).linear(0.6, 100)
    .composite([{ input: red }]).png().toFile(path.join(OUT, `${ex.id}-onphoto.png`));
  console.log(`${ex.id.padEnd(20)} paths=${info.lines.paths} chains=${info.lines.chains} seg/path=${info.lines.segsPerPath.mean} straight=${info.lines.straightShareByCount} len=${info.lines.totalLengthInDiagonals}diag ink=${info.inkPixelShareAt800}% reg=${info.registration.chamferToPhotoEdgesIdentity}/${info.registration.best.chamfer}@${best.s},${best.dx},${best.dy} mir=${info.registration.mirroredControl}`);
}
fs.writeFileSync(path.join(OUT, 'stats.json'), JSON.stringify(summary, null, 2));
console.log('wrote', path.join(OUT, 'stats.json'));
