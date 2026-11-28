// Generates baseline SVGs with the old non-AI edge engine in ../../server.
//   node make-baseline.mjs [--out baseline]
// convert.js writes its SVG next to the input, so each photo is first copied to
// <out>/_work/<id>.jpg (the site/ folder is never written to).
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const OUT = path.resolve(HERE, args.includes('--out') ? args[args.indexOf('--out') + 1] : 'baseline');
const SERVER = path.resolve(HERE, '../../server');
const WORK = path.join(OUT, '_work');
fs.mkdirSync(WORK, { recursive: true });
const map = JSON.parse(fs.readFileSync(path.join(HERE, 'examples.map.json'), 'utf8'));

for (const ex of map.examples) {
  const src = path.resolve(HERE, ex.photo);
  const tmp = path.join(WORK, ex.id + path.extname(src).toLowerCase());
  fs.copyFileSync(src, tmp);
  const flags = [ex.detailed && '--detailed', ex.cutout && '--cutout'].filter(Boolean);
  const out = execFileSync(process.execPath, ['scripts/convert.js', tmp, ...flags], { cwd: SERVER, encoding: 'utf8' });
  fs.renameSync(tmp.replace(/\.[^.]+$/, '.svg'), path.join(OUT, ex.id + '.svg'));
  console.log(`${ex.id} ${flags.join(' ')} -> ${out.trim().split('\n').pop()}`);
}
fs.rmSync(WORK, { recursive: true, force: true });
