// Compare our SVG line drawings with the PixTrace reference drawings.
//
//   node compare.mjs --ours <dir> [--out <report-dir>] [--size 1000] [--tol 0.01]
//                    [--ids id1,id2] [--no-sheet] [--quiet]
//
// For every example in examples.map.json, <dir>/<id>.svg is used (the reference
// stem or the photo stem are also accepted). Both drawings are flattened to
// polylines and rasterised as 1-px black lines on a W x H canvas whose long side
// is --size and whose aspect is the reference viewBox; our drawing is fitted and
// centred into it. Metrics (tolerance = --tol x canvas diagonal):
//   precision  share of our ink within tol of reference ink
//   recall     share of reference ink within tol of our ink
//   f1         harmonic mean (also f1@0.5% and f1@0.25%: stricter tolerances)
//   chamferOursToRef / chamferRefToOurs   mean distance in px, and as % diag
//   inkRatio   our ink pixels / reference ink pixels
//   pathRatio  our drawable elements (<path>, <line>...) / reference elements
//   strokeRatio our strokes / reference strokes, after chaining consecutive
//              paths that continue each other (the reference splits strokes at
//              junctions into consecutive <path>s)
//   noise      texture-noise: share of our ink with no reference ink within tol
//              (= 1 - precision); noiseFar uses 3 x tol and ignores small
//              misregistration, so it isolates invented texture/background ink.
// Writes <out>/report.json, <out>/summary.md and <out>/index.html (contact sheet:
// photo | reference | ours | overlay, reference blue, ours red, both purple).
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';
import { readSvg, toPolylines, dist } from './lib/svg.mjs';
import { rasterize, fitTransform, distanceTransform, countInk, dilate, inkToRgb, overlayRgb } from './lib/raster.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const opt = (k, d) => (argv.includes(k) ? argv[argv.indexOf(k) + 1] : d);
const flag = (k) => argv.includes(k);
if (!opt('--ours')) {
  console.error('usage: node compare.mjs --ours <dir-of-our-svgs> [--out report-dir] [--size 1000] [--tol 0.01] [--ids a,b] [--no-sheet]');
  process.exit(1);
}
const OURS = path.resolve(opt('--ours'));
const OUT = path.resolve(opt('--out', path.join(HERE, 'reports', path.basename(OURS))));
const SIZE = Number(opt('--size', 1000));
const TOLF = Number(opt('--tol', 0.01));
const IDS = opt('--ids') ? opt('--ids').split(',') : null;
const SHEET = !flag('--no-sheet');
// Extra, stricter tolerances (fractions of the diagonal): dense references such as
// lindaraja-mirador saturate F1 at 1%, so F1 is also reported at these.
const STRICT = [0.0025, 0.005];
const MAP = path.resolve(opt('--map', path.join(HERE, 'examples.map.json')));
const mapDir = path.dirname(MAP);
const map = JSON.parse(fs.readFileSync(MAP, 'utf8'));

fs.mkdirSync(path.join(OUT, 'img'), { recursive: true });
const ourFiles = fs.existsSync(OURS) ? fs.readdirSync(OURS).filter((f) => /\.svg$/i.test(f)) : [];
const stem = (p) => path.basename(p).replace(/\.[^.]+$/, '');
function findOurs(ex) {
  const want = [ex.id, stem(ex.reference), stem(ex.photo)].map((s) => s.toLowerCase());
  const f = ourFiles.find((x) => want.includes(stem(x).toLowerCase()));
  return f ? path.join(OURS, f) : null;
}

// Count strokes after chaining consecutive single-subpath paths that start where the previous ended.
function strokeCount(doc) {
  let n = 0, prevEnd = null;
  for (const el of doc.elements) {
    for (let k = 0; k < el.subpaths.length; k++) {
      const s = el.subpaths[k];
      const end = s.segs.length ? s.segs[s.segs.length - 1].p1 : s.start;
      const cont = k === 0 && prevEnd && dist(prevEnd, s.start) < 0.01 && el.subpaths.length === 1;
      if (!cont) n++;
      prevEnd = end;
    }
  }
  return n;
}

const r4 = (x) => (x == null || !isFinite(x) ? x : Math.round(x * 10000) / 10000);
const rows = [];
for (const ex of map.examples) {
  if (IDS && !IDS.includes(ex.id)) continue;
  const refDoc = readSvg(fs.readFileSync(path.resolve(mapDir, ex.reference), 'utf8'));
  const [, , rw, rh] = refDoc.viewBox;
  const W = rw >= rh ? SIZE : Math.round((SIZE * rw) / rh);
  const H = rw >= rh ? Math.round((SIZE * rh) / rw) : SIZE;
  const diag = Math.hypot(W, H), tol = TOLF * diag;
  const refInk = rasterize(toPolylines(refDoc), W, H, fitTransform(refDoc.viewBox, W, H).map);
  const refN = countInk(refInk);
  const row = { id: ex.id, detailed: ex.detailed, cutout: ex.cutout, canvas: [W, H], tolPx: r4(tol), refPaths: refDoc.elements.length, refStrokes: strokeCount(refDoc), refInk: refN };

  const oursPath = findOurs(ex);
  let oursInk = new Uint8Array(W * H);
  if (!oursPath) {
    Object.assign(row, { ours: null, missing: true, precision: 0, recall: 0, f1: 0 });
    for (const q of STRICT) row['f1@' + q * 100 + '%'] = 0;
  } else {
    const oursDoc = readSvg(fs.readFileSync(oursPath, 'utf8'));
    oursInk = rasterize(toPolylines(oursDoc), W, H, fitTransform(oursDoc.viewBox, W, H).map);
    const oursN = countInk(oursInk);
    const dRef = distanceTransform(refInk, W, H), dOurs = distanceTransform(oursInk, W, H);
    let tp = 0, far = 0, sumOR = 0, hitRef = 0, sumRO = 0;
    const tS = STRICT.map((q) => q * diag), tpS = STRICT.map(() => 0), hitS = STRICT.map(() => 0);
    for (let i = 0; i < W * H; i++) {
      if (oursInk[i]) { const d = Math.min(dRef[i], diag); sumOR += d; if (d <= tol) tp++; if (d > 3 * tol) far++; for (let j = 0; j < tS.length; j++) if (d <= tS[j]) tpS[j]++; }
      if (refInk[i]) { const d = Math.min(dOurs[i], diag); sumRO += d; if (d <= tol) hitRef++; for (let j = 0; j < tS.length; j++) if (d <= tS[j]) hitS[j]++; }
    }
    STRICT.forEach((q, j) => {
      const p = oursN ? tpS[j] / oursN : 0, rc = refN ? hitS[j] / refN : 0;
      row['f1@' + q * 100 + '%'] = r4(p + rc ? (2 * p * rc) / (p + rc) : 0);
    });
    const P = oursN ? tp / oursN : 0, Rc = refN ? hitRef / refN : 0;
    const oursAspect = oursDoc.viewBox[2] / oursDoc.viewBox[3], refAspect = rw / rh;
    Object.assign(row, {
      ours: path.relative(process.cwd(), oursPath),
      oursViewBox: oursDoc.viewBox,
      aspectMismatch: r4(Math.abs(Math.log(oursAspect / refAspect))),
      oursPaths: oursDoc.elements.length, oursStrokes: strokeCount(oursDoc), oursInk: oursN,
      precision: r4(P), recall: r4(Rc), f1: r4(P + Rc ? (2 * P * Rc) / (P + Rc) : 0),
      chamferOursToRef: r4(oursN ? sumOR / oursN : diag), chamferRefToOurs: r4(refN ? sumRO / refN : diag),
      chamferOursToRefPctDiag: r4((100 * (oursN ? sumOR / oursN : diag)) / diag),
      chamferRefToOursPctDiag: r4((100 * (refN ? sumRO / refN : diag)) / diag),
      inkRatio: r4(refN ? oursN / refN : null),
      pathRatio: r4(oursDoc.elements.length / Math.max(1, refDoc.elements.length)),
      strokeRatio: r4(strokeCount(oursDoc) / Math.max(1, strokeCount(refDoc))),
      noise: r4(oursN ? 1 - P : 0), noiseFar: r4(oursN ? far / oursN : 0),
    });
  }
  rows.push(row);

  if (SHEET) {
    const raw = (buf) => sharp(buf, { raw: { width: W, height: H, channels: 3 } }).png();
    // Thicken lines for the thumbnails, except on dense drawings where it would fill everything in.
    const thick = refN / (W * H) < 0.06 ? 1 : 0;
    const refD = dilate(refInk, W, H, thick), oursD = dilate(oursInk, W, H, thick);
    await raw(inkToRgb(refD, W, H)).toFile(path.join(OUT, 'img', `${ex.id}-ref.png`));
    await raw(inkToRgb(oursD, W, H)).toFile(path.join(OUT, 'img', `${ex.id}-ours.png`));
    await raw(overlayRgb(refD, oursD, W, H)).toFile(path.join(OUT, 'img', `${ex.id}-overlay.png`));
    await sharp(path.resolve(mapDir, ex.photo)).resize(W, H, { fit: 'fill' }).jpeg({ quality: 82 }).toFile(path.join(OUT, 'img', `${ex.id}-photo.jpg`));
  }
  if (!flag('--quiet')) console.log(`${ex.id.padEnd(20)} F1=${row.f1.toFixed(3)} P=${row.precision.toFixed(3)} R=${row.recall.toFixed(3)}${row.missing ? '  (missing)' : `  ink=${row.inkRatio} paths=${row.pathRatio} noiseFar=${row.noiseFar}`}`);
}

const KEYS = ['f1', 'f1@0.25%', 'f1@0.5%', 'precision', 'recall', 'chamferOursToRefPctDiag', 'chamferRefToOursPctDiag', 'inkRatio', 'pathRatio', 'strokeRatio', 'noise', 'noiseFar'];
const mean = (rs) => {
  const m = {};
  for (const k of KEYS) { const v = rs.map((r) => r[k]).filter((x) => typeof x === 'number' && isFinite(x)); m[k] = v.length ? r4(v.reduce((a, b) => a + b, 0) / v.length) : null; }
  return m;
};
const present = rows.filter((r) => !r.missing);
// Ratios are averaged in log space (geometric mean) so 0.5x and 2x balance out.
const geo = (k) => { const v = present.map((r) => r[k]).filter((x) => x > 0); return v.length ? r4(Math.exp(v.reduce((a, b) => a + Math.log(b), 0) / v.length)) : null; };
const summary = {
  n: rows.length, present: present.length, missing: rows.filter((r) => r.missing).map((r) => r.id),
  mean: mean(present),
  meanF1IncludingMissing: r4(rows.reduce((a, r) => a + r.f1, 0) / Math.max(1, rows.length)),
  geoMean: { inkRatio: geo('inkRatio'), pathRatio: geo('pathRatio'), strokeRatio: geo('strokeRatio') },
  byGroup: {
    detailed: mean(present.filter((r) => r.detailed)), normal: mean(present.filter((r) => !r.detailed)),
    cutout: mean(present.filter((r) => r.cutout)), full: mean(present.filter((r) => !r.cutout)),
  },
};
const report = { generated: new Date().toISOString(), ours: OURS, settings: { size: SIZE, tolFraction: TOLF, map: MAP }, summary, examples: rows };
fs.writeFileSync(path.join(OUT, 'report.json'), JSON.stringify(report, null, 2));

// Markdown summary table
const f = (x, d = 3) => (x == null ? '–' : typeof x === 'number' ? x.toFixed(d) : String(x));
const cols = ['f1', 'f1@0.5%', 'f1@0.25%', 'precision', 'recall', 'chamferOursToRefPctDiag', 'chamferRefToOursPctDiag', 'inkRatio', 'pathRatio', 'noise', 'noiseFar'];
const hdr = ['id', 'F1', 'F1@0.5%', 'F1@0.25%', 'P', 'R', 'cham o→r %', 'cham r→o %', 'ink', 'paths', 'noise', 'noiseFar'];
let md = `| ${hdr.join(' | ')} |\n|${hdr.map(() => '---').join('|')}|\n`;
for (const r of rows) md += `| ${r.id}${r.missing ? ' (missing)' : ''} | ${cols.map((k) => f(r[k], k.startsWith('cham') ? 2 : 3)).join(' | ')} |\n`;
md += `| **mean** | ${cols.map((k) => `**${f(summary.mean[k], k.startsWith('cham') ? 2 : 3)}**`).join(' | ')} |\n`;
fs.writeFileSync(path.join(OUT, 'summary.md'), md);

// HTML contact sheet
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
let html = `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>TracePix eval</title>
<style>body{font:14px system-ui,sans-serif;margin:16px;background:#fff;color:#111}table{border-collapse:collapse;margin-bottom:24px}td,th{border:1px solid #ccc;padding:3px 7px;text-align:right}th{background:#f3f3f3}td:first-child{text-align:left}
.ex{margin:28px 0}.grid{display:grid;grid-template-columns:repeat(4,1fr);gap:8px}.grid figure{margin:0}.grid img{width:100%;border:1px solid #ddd;background:#fff}figcaption{font-size:12px;color:#555}
.k{color:#555;font-size:12px}</style></head><body><h1>TracePix vs PixTrace reference</h1>
<p class="k">ours: ${esc(OURS)} · canvas long side ${SIZE}px · tolerance ${TOLF * 100}% of diagonal · ${esc(report.generated)}<br>
overlay: <span style="color:#1e5aff">reference</span>, <span style="color:#eb1e1e">ours</span>, <span style="color:#5a0078">both</span></p>`;
html += `<table><tr>${hdr.map((h) => `<th>${h}</th>`).join('')}</tr>`;
for (const r of rows) html += `<tr><td><a href="#${r.id}">${r.id}</a>${r.missing ? ' (missing)' : ''}</td>${cols.map((k) => `<td>${f(r[k], k.startsWith('cham') ? 2 : 3)}</td>`).join('')}</tr>`;
html += `<tr><th>mean</th>${cols.map((k) => `<th>${f(summary.mean[k], k.startsWith('cham') ? 2 : 3)}</th>`).join('')}</tr></table>`;
if (SHEET) for (const r of rows) {
  const ex = map.examples.find((e) => e.id === r.id);
  html += `<div class="ex" id="${r.id}"><h2>${esc(ex.caption)} <span class="k">${r.id}${ex.detailed ? ' · detailed' : ''}${ex.cutout ? ' · cutout' : ''} · F1 ${f(r.f1)} · P ${f(r.precision)} · R ${f(r.recall)} · ink ${f(r.inkRatio, 2)}× · paths ${f(r.pathRatio, 2)}×</span></h2>
<div class="grid"><figure><img loading="lazy" src="img/${r.id}-photo.jpg"><figcaption>photo</figcaption></figure><figure><img loading="lazy" src="img/${r.id}-ref.png"><figcaption>reference (${r.refPaths} paths)</figcaption></figure><figure><img loading="lazy" src="img/${r.id}-ours.png"><figcaption>ours${r.missing ? ' (missing)' : ` (${r.oursPaths} paths)`}</figcaption></figure><figure><a href="img/${r.id}-overlay.png"><img loading="lazy" src="img/${r.id}-overlay.png"></a><figcaption>overlay</figcaption></figure></div></div>`;
}
html += '</body></html>';
fs.writeFileSync(path.join(OUT, 'index.html'), html);

console.log(`\nmean over ${present.length}/${rows.length}: F1=${f(summary.mean.f1)} P=${f(summary.mean.precision)} R=${f(summary.mean.recall)} inkRatio(geo)=${f(summary.geoMean.inkRatio, 2)} pathRatio(geo)=${f(summary.geoMean.pathRatio, 2)} noiseFar=${f(summary.mean.noiseFar)}`);
console.log(`report: ${path.join(OUT, 'report.json')}\nsheet:  ${path.join(OUT, 'index.html')}`);
