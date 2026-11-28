// Run the real Rust pipeline (tracepix-cli convert) over the 12 examples and score it.
//   node cli-eval.mjs <name> [--tuning cfg.json] [--gen-from <run>] [--seed 42]
// --gen-from reuses runs/<run>/gen/<id>.png via --generated (no GPU); otherwise sd-cli runs.
import fs from 'node:fs'; import path from 'node:path'; import { spawnSync } from 'node:child_process';
import { score, combined } from './pipeline.mjs';
import sharp from 'sharp';
const a = process.argv.slice(2); const opt = (k, d) => (a.includes(k) ? a[a.indexOf(k) + 1] : d);
const name = a[0], tuning = opt('--tuning'), genFrom = opt('--gen-from'), seed = opt('--seed', '42');
const CLI = path.resolve('../target/release/tracepix-cli.exe');
const map = JSON.parse(fs.readFileSync('../eval/examples.map.json', 'utf8'));
const dir = path.resolve('runs', name); fs.mkdirSync(path.join(dir, 'svg'), { recursive: true });
const times = [];
for (const ex of map.examples) {
  // --blur-cutout s: emulate the lab's tracePreFilter by feeding a Gaussian-blurred photo (cutout examples only)
  let photo = path.resolve('../eval', ex.photo);
  if (opt('--blur-cutout') && ex.cutout) {
    const bp = path.resolve('cache/blurred', ex.id + '-' + opt('--blur-cutout') + '.png');
    if (!fs.existsSync(bp)) { fs.mkdirSync(path.dirname(bp), { recursive: true }); await sharp(photo).rotate().blur(+opt('--blur-cutout')).png().toFile(bp); }
    photo = bp;
  }
  const args = ['convert', photo, '-o', path.join(dir, 'svg', ex.id + '.svg'), '--seed', seed];
  if (ex.detailed) args.push('--detailed'); if (ex.cutout) args.push('--cutout');
  if (tuning) args.push('--tuning', path.resolve(tuning));
  const g = genFrom && path.resolve('runs', genFrom, 'gen', ex.id + '.png');
  if (g && fs.existsSync(g)) args.push('--generated', g);
  if (a.includes('--dump')) args.push('--stage-dump', path.join(dir, 'dump', ex.id));
  const t0 = Date.now();
  const r = spawnSync(CLI, args, { encoding: 'utf8', windowsHide: true });
  const dt = (Date.now() - t0) / 1000; times.push(dt);
  console.log(ex.id.padEnd(22), r.status === 0 ? 'ok' : 'FAIL ' + (r.stderr || '').slice(-300), dt.toFixed(1) + 's');
}
const rep = score(dir); const m = rep.summary.mean;
const line = { name, f1: m.f1, f1_05: m['f1@0.5%'], f1_025: m['f1@0.25%'], P: m.precision, R: m.recall, noiseFar: m.noiseFar, ink: rep.summary.geoMean.inkRatio, combined: +combined(m).toFixed(4), cliS: +(times.reduce((x, y) => x + y, 0) / times.length).toFixed(1), via: 'tracepix-cli' };
fs.appendFileSync('runs/results.jsonl', JSON.stringify(line) + '\n'); console.log(JSON.stringify(line));
