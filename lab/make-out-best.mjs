// Build out-best/ from a run: SVGs, the SD raster used as the gate, and the contact sheet
// (compare.mjs sheet + an extra "SD output" column).   node make-out-best.mjs <run>
import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process';
const run = process.argv[2], OUT = path.resolve('out-best');
fs.rmSync(OUT, { recursive: true, force: true });
fs.mkdirSync(path.join(OUT, 'svg'), { recursive: true }); fs.mkdirSync(path.join(OUT, 'gen'), { recursive: true });
for (const f of fs.readdirSync(`runs/${run}/svg`)) { fs.copyFileSync(`runs/${run}/svg/${f}`, path.join(OUT, f)); fs.copyFileSync(`runs/${run}/svg/${f}`, path.join(OUT, 'svg', f)); }
if (fs.existsSync(`runs/${run}/gen`)) for (const f of fs.readdirSync(`runs/${run}/gen`)) fs.copyFileSync(`runs/${run}/gen/${f}`, path.join(OUT, 'gen', f));
fs.copyFileSync(`runs/${run}/meta.json`, path.join(OUT, 'meta.json'));
execFileSync(process.execPath, ['../eval/compare.mjs', '--ours', path.join(OUT, 'svg'), '--out', OUT, '--quiet'], { stdio: 'inherit' });
let html = fs.readFileSync(path.join(OUT, 'index.html'), 'utf8');
html = html.replace('grid-template-columns:repeat(4,1fr)', 'grid-template-columns:repeat(5,1fr)');
html = html.replace(/(<figure><a href="img\/([^"]+)-overlay\.png">)/g, (m, a, id) => (fs.existsSync(path.join(OUT, 'gen', id + '.png')) ? `<figure><img loading="lazy" src="gen/${id}.png"><figcaption>SD output (gate)</figcaption></figure>` : `<figure><figcaption>no SD pass (full frame: annotator only)</figcaption></figure>`) + a);
html = html.replace('<h1>TracePix vs PixTrace reference</h1>', `<h1>TracePix lab best (${run}) vs PixTrace reference</h1>`);
fs.writeFileSync(path.join(OUT, 'index.html'), html);
console.log('wrote', OUT);
