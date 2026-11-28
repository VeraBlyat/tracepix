// node render.mjs out.png w svgA svgB ...  (side by side, each rendered at width w)
import fs from 'node:fs'; import sharp from 'sharp';
import { createRequire } from 'node:module';
const { Resvg } = createRequire(import.meta.url)('../eval/node_modules/@resvg/resvg-js');
const [out, w, ...svgs] = process.argv.slice(2);
const imgs = svgs.map((f) => new Resvg(fs.readFileSync(f, 'utf8'), { fitTo: { mode: 'width', value: +w }, background: 'white' }).render().asPng());
const metas = await Promise.all(imgs.map((b) => sharp(b).metadata()));
const H = Math.max(...metas.map((m) => m.height));
await sharp({ create: { width: +w * imgs.length, height: H, channels: 3, background: '#fff' } }).composite(imgs.map((b, i) => ({ input: b, left: i * +w, top: 0 }))).png().toFile(out);
