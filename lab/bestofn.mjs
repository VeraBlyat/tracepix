// Best-of-N seed selection by a no-reference heuristic.
//   node bestofn.mjs <outName> <run1> <run2> ... [--w-short 1] [--w-fill 2] [--oracle]
// Q = -(wShort * shortFrac + wFill * fillFrac)  (higher is better; stats from vectorize())
//   shortFrac: share of skeleton strokes shorter than 1% of the trace diagonal (fragments)
//   fillFrac : share of binary ink pixels whose 5x5 neighbourhood is all ink (solid fills / dense hatching)
import fs from 'node:fs'; import path from 'node:path';
import { score, combined } from './pipeline.mjs';
const a = process.argv.slice(2); const opt = (k, d) => (a.includes(k) ? +a[a.indexOf(k) + 1] : d);
const out = a[0]; const runs = a.slice(1).filter((x, i, arr) => !x.startsWith('--') && !(arr[i - 1] || '').startsWith('--w'));
const wS = opt('--w-short', 1), wF = opt('--w-fill', 2), oracle = a.includes('--oracle');
const metas = runs.map((r) => JSON.parse(fs.readFileSync(`runs/${r}/meta.json`, 'utf8')).metas);
const reps = oracle ? runs.map((r) => JSON.parse(fs.readFileSync(`runs/${r}/report/report.json`, 'utf8')).examples) : null;
const dir = `runs/${out}`; fs.mkdirSync(`${dir}/svg`, { recursive: true }); fs.mkdirSync(`${dir}/gen`, { recursive: true });
const picks = {};
for (const [i, m] of metas[0].entries()) {
  let best = 0, bq = -Infinity;
  runs.forEach((r, k) => {
    const s = metas[k][i];
    const q = oracle ? reps[k].find((e) => e.id === s.id)['f1@0.5%'] : -(wS * s.shortFrac + wF * s.fillFrac);
    if (q > bq) { bq = q; best = k; }
  });
  picks[m.id] = runs[best];
  fs.copyFileSync(`runs/${runs[best]}/svg/${m.id}.svg`, `${dir}/svg/${m.id}.svg`);
  if (fs.existsSync(`runs/${runs[best]}/gen/${m.id}.png`)) fs.copyFileSync(`runs/${runs[best]}/gen/${m.id}.png`, `${dir}/gen/${m.id}.png`);
}
const rep = score(path.resolve(dir));
const mm = rep.summary.mean;
console.log(JSON.stringify({ name: out, f1: mm.f1, f1_05: mm['f1@0.5%'], f1_025: mm['f1@0.25%'], noiseFar: mm.noiseFar, combined: +combined(mm).toFixed(4), picks }));
fs.appendFileSync('runs/results.jsonl', JSON.stringify({ name: out, f1: mm.f1, f1_05: mm['f1@0.5%'], f1_025: mm['f1@0.25%'], P: mm.precision, R: mm.recall, noiseFar: mm.noiseFar, ink: rep.summary.geoMean.inkRatio, combined: +combined(mm).toFixed(4), bestOf: runs, oracle, wS, wF }) + '\n');
