// Photo loading, IS-Net cutout and line-art annotators (ONNX, CPU).
// Every step here is meant to be ported 1:1 to Rust (image + ort); see best-config.json.
import path from 'node:path';
import fs from 'node:fs';
import sharp from 'sharp';
import ort from 'onnxruntime-node';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const MODELS = path.resolve(HERE, '../../runtime/models');
const sessions = {};
async function session(name) {
  if (!sessions[name]) sessions[name] = await ort.InferenceSession.create(path.join(MODELS, name), { intraOpNumThreads: 8 });
  return sessions[name];
}

/** Decode photo (EXIF-rotated) to raw RGB {data,w,h}. */
export async function loadPhoto(file) {
  const { data, info } = await sharp(file).rotate().removeAlpha().raw().toBuffer({ resolveWithObject: true });
  return { data, w: info.width, h: info.height };
}

/** Resize raw RGB/gray with sharp. kernel: 'lanczos3' | 'linear' | 'cubic' */
export async function resizeRaw(img, W, H, ch = 3, kernel = 'lanczos3') {
  const { data } = await sharp(img.data, { raw: { width: img.w, height: img.h, channels: ch } })
    .resize(W, H, { fit: 'fill', kernel }).toColourspace(ch === 1 ? 'b-w' : 'srgb').raw().toBuffer({ resolveWithObject: true });
  return { data, w: W, h: H };
}

/**
 * IS-Net general-use (rembg): 1024x1024 lanczos, x/255 - 0.5 (std 1), output[0]
 * min-max normalised, resized back with lanczos. Returns Uint8Array mask 0..255 at photo size.
 */
export async function isnetMask(photo) {
  const s = await session('isnet-general-use.onnx');
  const S = 1024;
  const r = await resizeRaw(photo, S, S, 3, 'lanczos3');
  const t = new Float32Array(3 * S * S);
  for (let i = 0; i < S * S; i++) for (let c = 0; c < 3; c++) t[c * S * S + i] = r.data[i * 3 + c] / 255 - 0.5;
  const out = await s.run({ [s.inputNames[0]]: new ort.Tensor('float32', t, [1, 3, S, S]) });
  const p = out[s.outputNames[0]].data;
  let mn = Infinity, mx = -Infinity;
  for (let i = 0; i < S * S; i++) { if (p[i] < mn) mn = p[i]; if (p[i] > mx) mx = p[i]; }
  const m8 = Buffer.alloc(S * S);
  for (let i = 0; i < S * S; i++) m8[i] = Math.round(((p[i] - mn) / (mx - mn || 1)) * 255);
  const back = await resizeRaw({ data: m8, w: S, h: S }, photo.w, photo.h, 1, 'lanczos3');
  return back.data;
}

/** Composite photo over white using mask as alpha: out = a*rgb + (1-a)*255. */
export function compositeWhite(photo, mask) {
  const d = Buffer.alloc(photo.data.length);
  for (let i = 0; i < photo.w * photo.h; i++) {
    const a = mask[i] / 255;
    for (let c = 0; c < 3; c++) d[i * 3 + c] = Math.round(photo.data[i * 3 + c] * a + 255 * (1 - a));
  }
  return { data: d, w: photo.w, h: photo.h };
}

/**
 * Run a line-art annotator. Returns Float32Array "ink" map in 0..1 (1 = line,
 * i.e. white-on-black ControlNet convention) at the annotator resolution {w,h}.
 * annLong: long side of the annotator input (rounded to a multiple of 8).
 *  - lineart / lineart_coarse (Buuta): input uint8 NHWC BGR; output [1,3,H',W'] already
 *    inverted (lines bright); channel 0 is used; H',W' = ceil(H/4)*4 (cropped back to H,W).
 *  - contour (ipsilondev informative drawings): input float NCHW RGB /255; output black
 *    lines on white -> ink = 1 - out.
 */
export async function annotate(img, annotator, annLong) {
  const sc = annLong / Math.max(img.w, img.h);
  const w = Math.max(8, Math.round((img.w * sc) / 8) * 8), h = Math.max(8, Math.round((img.h * sc) / 8) * 8);
  const r = await resizeRaw(img, w, h, 3, 'lanczos3');
  const ink = new Float32Array(w * h);
  if (annotator === 'lineart' || annotator === 'lineart_coarse') {
    const s = await session(annotator + '.onnx');
    const bgr = new Uint8Array(w * h * 3);
    for (let i = 0; i < w * h; i++) { bgr[i * 3] = r.data[i * 3 + 2]; bgr[i * 3 + 1] = r.data[i * 3 + 1]; bgr[i * 3 + 2] = r.data[i * 3]; }
    const out = await s.run({ image: new ort.Tensor('uint8', bgr, [1, h, w, 3]) });
    const o = out.output, [, , OH, OW] = o.dims;
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) ink[y * w + x] = Math.min(1, Math.max(0, o.data[y * OW + x]));
  } else if (annotator === 'contour') {
    const s = await session('contour.onnx');
    const t = new Float32Array(3 * w * h);
    for (let i = 0; i < w * h; i++) for (let c = 0; c < 3; c++) t[c * w * h + i] = r.data[i * 3 + c] / 255;
    const out = await s.run({ image: new ort.Tensor('float32', t, [1, 3, h, w]) });
    const o = out.lines.data;
    for (let i = 0; i < w * h; i++) ink[i] = Math.min(1, Math.max(0, 1 - o[i]));
  } else throw new Error('unknown annotator ' + annotator);
  return { ink, w, h };
}

/** Float 0..1 map -> 8-bit gray buffer (optionally inverted). */
export function toGray8(f, invert = false) {
  const b = Buffer.alloc(f.length);
  for (let i = 0; i < f.length; i++) b[i] = Math.round((invert ? 1 - f[i] : f[i]) * 255);
  return b;
}

export async function savePng(file, buf, w, h, ch = 1) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  await sharp(buf, { raw: { width: w, height: h, channels: ch } }).png().toFile(file);
}

/**
 * Mask clean-up (applied to the IS-Net mask at photo size):
 *  - softness = #(25 < m < 230) / #(m >= 128). If softness > maxSoft the mask is judged
 *    unreliable (IS-Net unsure, e.g. a facade filling the frame) -> return null (no cutout).
 *  - islands: 8-connected components of (m >= 128) whose area < islandFrac * largest are
 *    zeroed (including their soft fringe within 2 px), e.g. a stray berry next to the butterfly.
 */
export function cleanMask(mask, w, h, { maxSoft = 0.6, islandFrac = 0.05 } = {}) {
  return cleanMaskImpl(mask, w, h, maxSoft, islandFrac);
}
function cleanMaskImpl(mask, w, h, maxSoft, islandFrac) {
  let fg = 0, soft = 0;
  for (let i = 0; i < w * h; i++) { if (mask[i] >= 128) fg++; if (mask[i] > 25 && mask[i] < 230) soft++; }
  if (!fg || soft / fg > maxSoft) return { mask: null, softness: fg ? soft / fg : 1 };
  const lab = new Int32Array(w * h), areas = [0], st = [];
  for (let s = 0; s < w * h; s++) {
    if (mask[s] < 128 || lab[s]) continue;
    const id = areas.length; let a = 0; lab[s] = id; st.push(s);
    while (st.length) {
      const i = st.pop(); a++; const x = i % w, y = (i / w) | 0;
      for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
        const X = x + dx, Y = y + dy; if (X < 0 || Y < 0 || X >= w || Y >= h) continue;
        const j = Y * w + X; if (mask[j] >= 128 && !lab[j]) { lab[j] = id; st.push(j); }
      }
    }
    areas.push(a);
  }
  const big = Math.max(...areas);
  const out = Uint8Array.from(mask);
  const drop = new Uint8Array(areas.length); areas.forEach((a, k) => { if (k && a < islandFrac * big) drop[k] = 1; });
  // zero dropped components and their soft fringe (pixels < 128 within 2 px of a dropped component)
  for (let i = 0; i < w * h; i++) if (lab[i] && drop[lab[i]]) {
    const x = i % w, y = (i / w) | 0;
    for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) {
      const X = x + dx, Y = y + dy; if (X < 0 || Y < 0 || X >= w || Y >= h) continue;
      const j = Y * w + X; if (!lab[j] || drop[lab[j]]) out[j] = 0;
    }
  }
  return { mask: out, softness: soft / fg, islandsDropped: drop.reduce((a, b) => a + b, 0) };
}
