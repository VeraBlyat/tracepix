// TracePix lab pipeline: photo -> [IS-Net cutout] -> annotator -> control image ->
// sd-cli (SD1.5 + ControlNet lineart) -> generated PNG -> vectorize -> SVG.
//
//   node pipeline.mjs <config.json> [--ids a,b] [--no-score] [--name runName] [--set key=val ...]
//
// Config keys: see configs/base.json. --set does dotted overrides (JSON values), e.g.
//   --set gen.ctrl=0.8 --set vec.high=0.6
// Outputs lab/runs/<name>/{svg/<id>.svg, gen/<id>.png, meta.json} and, unless --no-score,
// runs ../eval/compare.mjs into lab/runs/<name>/report.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync, execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';
import { loadPhoto, isnetMask, cleanMask, compositeWhite, annotate, toGray8, savePng, resizeRaw } from './lib/prep.mjs';
import { vectorize } from './lib/vec.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const SD = path.join(ROOT, 'runtime/sd/sd-cli.exe');
const MODELS = path.join(ROOT, 'runtime/models');
const EVAL = path.join(ROOT, 'eval');
const CACHE = path.join(HERE, 'cache');

const argv = process.argv.slice(2);
const opt = (k, d) => (argv.includes(k) ? argv[argv.indexOf(k) + 1] : d);
const deepMerge = (a, b) => {
  const o = structuredClone(a);
  for (const [k, v] of Object.entries(b || {})) o[k] = v && typeof v === 'object' && !Array.isArray(v) && o[k] && typeof o[k] === 'object' ? deepMerge(o[k], v) : v;
  return o;
};
export function loadConfig(file, sets = []) {
  let cfg = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (cfg.extends) cfg = deepMerge(loadConfig(path.resolve(path.dirname(file), cfg.extends)), cfg);
  delete cfg.extends;
  for (const s of sets) {
    const i = s.indexOf('='), keys = s.slice(0, i).split('.');
    let v = s.slice(i + 1); try { v = JSON.parse(v); } catch {}
    let o = cfg; for (const k of keys.slice(0, -1)) o = o[k] ??= {};
    o[keys.at(-1)] = v;
  }
  return cfg;
}
const hash = (x) => crypto.createHash('sha1').update(typeof x === 'string' || Buffer.isBuffer(x) ? x : JSON.stringify(x)).digest('hex').slice(0, 16);

/** Generation size: long side = L, short side rounded to a multiple of 64 (min 64). */
export function genSize(pw, ph, L) {
  const s = Math.max(64, Math.round(((L * Math.min(pw, ph)) / Math.max(pw, ph)) / 64) * 64);
  return pw >= ph ? [L, s] : [s, L];
}
export function canvasSize(pw, ph) {
  return pw >= ph ? [2400, Math.round((2400 * ph) / pw)] : [Math.round((2400 * pw) / ph), 2400];
}

async function cached(file, make) {
  if (fs.existsSync(file)) return;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  await make(file);
}
async function readGrayF(file, W, H) {
  let s = sharp(file).removeAlpha().greyscale();
  if (W) s = s.resize(W, H, { fit: 'fill', kernel: 'linear' });
  const { data, info } = await s.raw().toBuffer({ resolveWithObject: true });
  const f = new Float32Array(info.width * info.height);
  for (let i = 0; i < f.length; i++) f[i] = data[i * info.channels] / 255;
  return { f, w: info.width, h: info.height };
}

/** Optional photo pre-filter before the annotator: median (odd px window) then Gaussian blur (sigma px). */
async function preFilter(img, pf) {
  if (!pf || (!pf.median && !pf.blur)) return img;
  let s = sharp(img.data, { raw: { width: img.w, height: img.h, channels: 3 } });
  if (pf.median) s = s.median(pf.median);
  if (pf.blur) s = s.blur(pf.blur);
  return { data: await s.raw().toBuffer(), w: img.w, h: img.h };
}
export async function runExample(ex, cfg, runDir) {
  const t0 = Date.now(), timing = {};
  const effective = deepMerge(cfg, (ex.detailed ? cfg.detailed : cfg.normal) || {});
  let C = effective;
  const photoFile = path.resolve(EVAL, ex.photo);
  const photo = await loadPhoto(photoFile);
  let useCut = C.cutout === 'flag' ? ex.cutout : C.cutout === 'on';
  // 1. mask
  let mask = null;
  if (useCut) {
    const mf = path.join(CACHE, 'mask', ex.id + '.png');
    await cached(mf, async (f) => { const m = await isnetMask(photo); await savePng(f, Buffer.from(m), photo.w, photo.h); });
    mask = (await sharp(mf).extractChannel(0).raw().toBuffer());
    if (C.maskClean !== false) {
      const cm = cleanMask(mask, photo.w, photo.h, C.maskClean || {});
      if (!cm.mask) useCut = false; else mask = Buffer.from(cm.mask);
    }
  }
  // full-frame overrides (no cutout, or the mask was rejected): e.g. no photo pre-filter for dense scenes
  if (!useCut && cfg.fullFrame) C = deepMerge(C, cfg.fullFrame);
  timing.mask = Date.now() - t0;
  // 2. annotator on (composited) photo
  const pf = C.preFilter ? `pf${C.preFilter.median || 0}_${C.preFilter.blur || 0}-` : '';
  const annKey = `${pf}${ex.id}-${C.annotator}-${C.annLong}-${useCut ? (C.maskClean === false ? 'cutraw' : 'cut' + (C.maskClean?.islandFrac ?? '')) : 'full'}`;
  const af = path.join(CACHE, 'annot', annKey + '.png');
  const ta = Date.now();
  await cached(af, async (f) => {
    const src = await preFilter(useCut ? compositeWhite(photo, mask) : photo, C.preFilter);
    const a = await annotate(src, C.annotator, C.annLong);
    await savePng(f, toGray8(a.ink), a.w, a.h);
  });
  timing.annot = Date.now() - ta;
  const [OW, OH] = canvasSize(photo.w, photo.h);
  let src, srcW, srcH, gate = null;
  let annot = await readGrayF(af);
  if ((C.traceAnnLong && C.traceAnnLong !== C.annLong) || C.tracePreFilter) {
    // separate annotator pass (higher resolution) used only as the tracing source / gate
    const tpf = C.tracePreFilter ? `tpf${C.tracePreFilter.median || 0}_${C.tracePreFilter.blur || 0}-` : '';
    const af2 = path.join(CACHE, 'annot', tpf + annKey.replace(`-${C.annLong}-`, `-${C.traceAnnLong || C.annLong}-`) + '.png');
    await cached(af2, async (f) => {
      const src = await preFilter(await preFilter(useCut ? compositeWhite(photo, mask) : photo, C.preFilter), C.tracePreFilter);
      const a = await annotate(src, C.annotator, C.traceAnnLong || C.annLong);
      await savePng(f, toGray8(a.ink), a.w, a.h);
    });
    annot = await readGrayF(af2);
  }
  const mode = C.fullFrameMode && !useCut ? C.fullFrameMode : C.mode; // e.g. full-frame scenes -> 'direct'
  if (mode === 'direct') {
    src = annot.f; srcW = annot.w; srcH = annot.h;
  } else {
    const G = C.gen;
    const [W, H] = genSize(photo.w, photo.h, G.long);
    // 3. control image: annotator ink (white lines on black) resized to W x H (lanczos),
    //    optional gamma / gain: ctrl = clamp(gain * ink^gamma)
    const ctrlFile = path.join(CACHE, 'ctrl', `${annKey}-${W}x${H}-${G.ctrlGain ?? 1}-${G.ctrlGamma ?? 1}.png`);
    await cached(ctrlFile, async (f) => {
      const r = await readGrayF(af, W, H);
      const b = Buffer.alloc(W * H);
      for (let i = 0; i < W * H; i++) b[i] = Math.round(255 * Math.min(1, (G.ctrlGain ?? 1) * Math.pow(r.f[i], G.ctrlGamma ?? 1)));
      await sharp(b, { raw: { width: W, height: H, channels: 1 } }).toColourspace('srgb').png().toFile(f);
    });
    const prompt = (ex.detailed && G.promptDetailed ? G.promptDetailed : G.prompt).replace('{subject}', G.useCaption ? ex.caption : (G.genericSubject || 'the subject'));
    const args = ['-M', 'img_gen', '-m', path.join(MODELS, G.model || 'v1-5-pruned-emaonly-fp16.safetensors'),
      '--control-net', path.join(MODELS, G.controlnet || 'control_v11p_sd15_lineart_fp16.safetensors'),
      '--control-image', ctrlFile, '--control-strength', String(G.ctrl),
      '-p', prompt, '-n', G.negative, '-W', String(W), '-H', String(H), '--steps', String(G.steps),
      '--cfg-scale', String(G.cfg), '--sampling-method', G.sampler, '--scheduler', G.scheduler, '-s', String(G.seed)];
    if (G.vaeTiling) args.push('--vae-tiling');
    if (G.backend) args.push('--backend', G.backend);
    if (G.extra) args.push(...G.extra);
    let initFile = null;
    if (mode === 'img2img') {
      // init: annotator lines as black-on-white RGB at W x H (or the composited photo)
      initFile = path.join(CACHE, 'init', `${annKey}-${W}x${H}-${G.init}.png`);
      await cached(initFile, async (f) => {
        if (G.init === 'photo') {
          const src0 = useCut ? compositeWhite(photo, mask) : photo;
          const r = await resizeRaw(src0, W, H, 3);
          await sharp(r.data, { raw: { width: W, height: H, channels: 3 } }).png().toFile(f);
        } else {
          const r = await readGrayF(af, W, H);
          await sharp(toGray8(r.f, true), { raw: { width: W, height: H, channels: 1 } }).toColourspace('srgb').png().toFile(f);
        }
      });
      args.push('-i', initFile, '--strength', String(G.strength));
    }
    const key = hash([args.map((a) => a.replace(ROOT, '')), hash(fs.readFileSync(ctrlFile)), initFile && hash(fs.readFileSync(initFile))]);
    const gf = path.join(CACHE, 'gen', `${ex.id}-${key}.png`);
    const tg = Date.now();
    if (!fs.existsSync(gf)) {
      fs.mkdirSync(path.dirname(gf), { recursive: true });
      let r;
      for (let attempt = 0; attempt < 8; attempt++) {
        r = spawnSync(SD, [...args, ...(G.runtimeFlags || []), '-o', gf, '--disable-image-metadata'], { encoding: 'utf8', maxBuffer: 64 << 20, windowsHide: true });
        if (r.status === 0 && fs.existsSync(gf)) break;
        // other agents compile Rust on this box; sd.cpp refuses to start when free commit is low
        console.error(`sd-cli attempt ${attempt + 1} failed (${r.status}); retrying in 30 s`);
        Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 30000);
      }
      if (r.status !== 0 || !fs.existsSync(gf)) throw new Error(`sd-cli failed (${r.status}): ${(r.stderr || '').slice(-1500)} ${(r.stdout || '').slice(-500)}`);
      timing.gen = Date.now() - tg;
      timing.genCached = false;
    } else timing.genCached = true;
    fs.mkdirSync(path.join(runDir, 'gen'), { recursive: true });
    fs.copyFileSync(gf, path.join(runDir, 'gen', ex.id + '.png'));
    const g = await readGrayF(gf);
    // generated image is black lines on white: ink = 1 - gray
    src = g.f.map((v) => 1 - v); srcW = g.w; srcH = g.h;
    if (C.vec.gate === 'genByAnnot') gate = annot; // keep generated ink only near annotator lines
    else if (C.vec.gate === 'annotByGen') {          // keep annotator ink only near generated lines
      gate = { f: src, w: srcW, h: srcH };
      src = annot.f; srcW = annot.w; srcH = annot.h;
    }
  }
  const tv = Date.now();
  const res = vectorize(src, srcW, srcH, OW, OH, C.vec, {
    mask: useCut ? mask : null, maskW: photo.w, maskH: photo.h,
    gate: gate?.f, gateW: gate?.w, gateH: gate?.h,
  });
  timing.vec = Date.now() - tv;
  fs.mkdirSync(path.join(runDir, 'svg'), { recursive: true });
  fs.writeFileSync(path.join(runDir, 'svg', ex.id + '.svg'), res.svg);
  return { id: ex.id, ...res.stats, timing };
}

export function score(runDir) {
  const out = execFileSync(process.execPath, [path.join(EVAL, 'compare.mjs'), '--ours', path.join(runDir, 'svg'), '--out', path.join(runDir, 'report'), '--quiet'], { encoding: 'utf8', cwd: EVAL });
  const rep = JSON.parse(fs.readFileSync(path.join(runDir, 'report', 'report.json'), 'utf8'));
  return rep;
}
// Combined score used for ranking: F1@0.5% - 0.5 * noiseFar (both means over 12 examples).
export const combined = (m) => m['f1@0.5%'] - 0.5 * m.noiseFar;

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const sets = []; argv.forEach((a, i) => { if (a === '--set') sets.push(argv[i + 1]); });
  const cfgFile = argv[0];
  const cfg = loadConfig(cfgFile, sets);
  const name = opt('--name', cfg.name || path.basename(cfgFile, '.json'));
  const runDir = path.join(HERE, 'runs', name);
  fs.mkdirSync(runDir, { recursive: true });
  const map = JSON.parse(fs.readFileSync(path.join(EVAL, 'examples.map.json'), 'utf8'));
  const ids = opt('--ids') ? opt('--ids').split(',') : null;
  const metas = [];
  for (const ex of map.examples) {
    if (ids && !ids.includes(ex.id)) continue;
    const m = await runExample(ex, cfg, runDir);
    metas.push(m);
    console.log(`${ex.id.padEnd(20)} paths=${m.paths} dens=${m.density.toFixed(1)} gen=${m.timing.genCached ? 'cached' : (m.timing.gen / 1000).toFixed(1) + 's'}`);
  }
  fs.writeFileSync(path.join(runDir, 'meta.json'), JSON.stringify({ cfg, metas }, null, 1));
  if (!argv.includes('--no-score') && !ids) {
    const rep = score(runDir);
    const m = rep.summary.mean;
    const line = { name, f1: m.f1, f1_05: m['f1@0.5%'], f1_025: m['f1@0.25%'], P: m.precision, R: m.recall, noiseFar: m.noiseFar, ink: rep.summary.geoMean.inkRatio, combined: +combined(m).toFixed(4), genS: +(metas.filter((x) => !x.timing.genCached).reduce((a, x) => a + x.timing.gen, 0) / Math.max(1, metas.filter((x) => !x.timing.genCached).length) / 1000).toFixed(1) };
    fs.appendFileSync(path.join(HERE, 'runs', 'results.jsonl'), JSON.stringify({ ...line, sets, cfgFile: path.basename(cfgFile) }) + '\n');
    console.log(JSON.stringify(line));
  }
}
