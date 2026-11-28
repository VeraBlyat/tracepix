// Real end-to-end timing through tracepix-cli (sd-cli included). node timing.mjs <cfg> <label>
import { spawnSync } from 'node:child_process';
const P = { chair: ['../../site/examples/Shaker_no._7_rocking_chair_Rocking_Chair,_1878–1910_(CH_18460985-2)_web.jpg', ['--cutout']],
  daff: ['../../site/examples/1981_Daffodils_(Narcissus)_crop_web.jpg', ['--cutout', '--detailed']],
  street: ['../../site/examples/pexels-kaybee-photography-664870201-40114330_crop_web.jpg', ['--cutout']] };
const [cfg, label] = process.argv.slice(2);
for (const [k, [p, f]] of Object.entries(P)) for (const run of [1, 2]) {
  if (k !== 'chair' && run === 2) continue;
  const t = Date.now();
  const r = spawnSync('../target/release/tracepix-cli.exe', ['convert', p, '-o', `scratch/t-${k}.svg`, '--seed', '42', '--tuning', cfg, ...f], { encoding: 'utf8' });
  console.log(label, k, 'run' + run, ((Date.now() - t) / 1000).toFixed(1) + 's', r.status);
}
