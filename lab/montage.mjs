// node montage.mjs <out.png> <runA> [runB ...] [--ids a,b] [--cell 300] [--gen]
// Rows = examples, columns = reference, then each run's "ours" render (or gen PNG with --gen).
import fs from 'node:fs'; import path from 'node:path'; import sharp from 'sharp';
const a = process.argv.slice(2); const opt = (k, d) => (a.includes(k) ? a[a.indexOf(k) + 1] : d);
const out = a[0]; const runs = a.slice(1).filter((x, i, arr) => !x.startsWith('--') && !(arr[i - 1] || '').match(/^--(ids|cell)$/));
const cell = +opt('--cell', 300);
const map = JSON.parse(fs.readFileSync('../eval/examples.map.json', 'utf8'));
let ids = map.examples.map((e) => e.id); if (opt('--ids')) ids = opt('--ids').split(',');
const cols = 1 + runs.length * (a.includes('--gen') ? 2 : 1);
const comps = [];
for (const [r, id] of ids.entries()) {
  const imgs = [`runs/${runs[0]}/report/img/${id}-ref.png`];
  for (const run of runs) { imgs.push(`runs/${run}/report/img/${id}-ours.png`); if (a.includes('--gen')) imgs.push(`runs/${run}/gen/${id}.png`); }
  for (const [c, f] of imgs.entries()) if (fs.existsSync(f)) comps.push({ input: await sharp(f).resize(cell, cell, { fit: 'contain', background: '#fff' }).png().toBuffer(), left: c * cell, top: r * cell });
}
await sharp({ create: { width: cols * cell, height: ids.length * cell, channels: 3, background: '#fff' } }).composite(comps).png().toFile(out);
