// Geometry drift of SD output vs the annotator (its own control signal).
//   node drift.mjs <run> [annLong=768]
// Both maps resized to 1024 long side, binarised (gen ink >= 0.5, annot >= 0.3), thinned.
// Reports, per example: median and mean distance (px @1024) from generated skeleton pixels to the
// nearest annotator skeleton pixel (pixels within 12 px only = "matched"), and the share of
// generated skeleton farther than 12 px ("invented").
import fs from 'node:fs'; import path from 'node:path'; import sharp from 'sharp';
import { createRequire } from 'node:module';
import { distanceTransform } from '../eval/lib/raster.mjs';
const T = createRequire(import.meta.url)('./lib/trace.cjs');
const run = process.argv[2];
const meta = JSON.parse(fs.readFileSync(`runs/${run}/meta.json`, 'utf8'));
const cfg = meta.cfg; const annLong = cfg.annLong;
const map = JSON.parse(fs.readFileSync('../eval/examples.map.json', 'utf8'));
async function bin(file, W, H, thr, inv) {
  const { data } = await sharp(file).removeAlpha().greyscale().resize(W, H, { fit: 'fill' }).raw().toBuffer({ resolveWithObject: true });
  const b = new Uint8Array(W * H); for (let i = 0; i < W * H; i++) { const v = data[i] / 255; b[i] = (inv ? 1 - v : v) >= thr ? 1 : 0; }
  for (let x = 0; x < W; x++) b[x] = b[(H - 1) * W + x] = 0; for (let y = 0; y < H; y++) b[y * W] = b[y * W + W - 1] = 0;
  return T.thin(b, W, H);
}
const rows = []; let all = [];
for (const ex of map.examples) {
  const g = `runs/${run}/gen/${ex.id}.png`; if (!fs.existsSync(g)) continue;
  const a = fs.readdirSync('cache/annot').find((f) => f.startsWith(`${ex.id}-${cfg.annotator}-${annLong}-`));
  const m = await sharp(g).metadata(); const s = 1024 / Math.max(m.width, m.height);
  const W = Math.round(m.width * s), H = Math.round(m.height * s);
  const G = await bin(g, W, H, 0.5, true), A = await bin('cache/annot/' + a, W, H, 0.3, false);
  const D = distanceTransform(A, W, H);
  const d = []; let far = 0, n = 0;
  for (let i = 0; i < W * H; i++) if (G[i]) { n++; if (D[i] > 12) far++; else d.push(D[i]); }
  d.sort((x, y) => x - y); all = all.concat(d);
  rows.push({ id: ex.id, median: d[d.length >> 1], mean: d.reduce((p, q) => p + q, 0) / d.length, invented: far / n });
}
for (const r of rows) console.log(r.id.padEnd(22), 'median', r.median.toFixed(2), 'mean', r.mean.toFixed(2), 'invented', (100 * r.invented).toFixed(1) + '%');
all.sort((x, y) => x - y);
const mean = (k) => rows.reduce((p, r) => p + r[k], 0) / rows.length;
console.log(JSON.stringify({ run, medianPx1024: +all[all.length >> 1].toFixed(2), meanPx1024: +mean('mean').toFixed(2), invented: +mean('invented').toFixed(3) }));
