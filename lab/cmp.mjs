// node cmp.mjs runA runB ... : per-example F1@0.5% / noiseFar / ink table
import fs from 'node:fs';
const runs = process.argv.slice(2);
const reps = runs.map((r) => JSON.parse(fs.readFileSync(`runs/${r}/report/report.json`, 'utf8')));
console.log('id'.padEnd(20) + runs.map((r) => r.slice(0, 24).padStart(26)).join(''));
for (const [i, ex] of reps[0].examples.entries()) {
  console.log(ex.id.padEnd(20) + reps.map((rp) => { const e = rp.examples[i]; return `${e["f1@0.5%"].toFixed(3)}/${e.noiseFar.toFixed(3)}/${e.inkRatio?.toFixed(2)}/${e.strokeRatio?.toFixed(1)}`.padStart(26); }).join(''));
}
console.log('mean'.padEnd(20) + reps.map((rp) => { const m = rp.summary.mean; return `${m['f1@0.5%'].toFixed(3)}/${m.noiseFar.toFixed(3)}/${m.inkRatio.toFixed(2)}`.padStart(20); }).join(''));
