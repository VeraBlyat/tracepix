// results.jsonl -> markdown table (last entry per run name)
import fs from 'node:fs';
const rows = new Map();
for (const l of fs.readFileSync('runs/results.jsonl', 'utf8').trim().split('\n')) { const r = JSON.parse(l); rows.set(r.name, r); }
const names = process.argv.slice(2);
const f = (x, d = 3) => (x == null ? '–' : x.toFixed(d));
console.log('| run | F1@1% | F1@0.5% | F1@0.25% | P | R | noiseFar | ink (geo) | combined | SD s/img |\n|---|---|---|---|---|---|---|---|---|---|');
for (const n of names.length ? names : [...rows.keys()]) { const r = rows.get(n); if (!r) continue;
  console.log(`| ${n} | ${f(r.f1)} | ${f(r.f1_05)} | ${f(r.f1_025)} | ${f(r.P)} | ${f(r.R)} | ${f(r.noiseFar)} | ${f(r.ink, 2)} | ${f(r.combined)} | ${r.genS ? r.genS : '–'} |`); }
