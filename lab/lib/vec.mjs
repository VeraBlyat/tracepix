// Raster line image -> reference-style SVG.
// Steps (all parameters in P, documented in best-config.json "vectorize"):
//  1. ink map (0..1, 1 = line) resized to the trace grid: long side P.traceLong, bilinear.
//  2. optional "keep near annotator" gate (hybrid): ink is zeroed where the annotator
//     ink map (dilated by P.gateRadius px, at trace grid) is below P.gateThresh.
//  3. hysteresis threshold: seed pixels ink >= P.high, grow 8-connected into ink >= P.low.
//  4. cutout: zero ink outside the IS-Net mask (mask >= 128) dilated by P.maskDilate px.
//  5. remove 8-connected components with fewer than P.minArea pixels.
//  6. Zhang-Suen thinning + staircase removal; skeleton graph tracing, split at junctions.
//  7. gap linking (P.linkGap px), then filtering: free strokes < P.minLen dropped,
//     spurs (one end at junction) < P.spurLen dropped, junction bridges kept.
//  8. Gaussian point smoothing (P.smoothSigma), corner split (55deg/5pt window),
//     Schneider cubic fit with max error P.fitError (trace-grid px), near-straight -> L.
//  9. Output canvas: long side 2400, coordinates scaled by 2400/traceLong (independent x/y
//     scale so the photo aspect is restored exactly when the trace grid was stretched).
// 10. Cutout outline: marching squares on mask (blur 1.2, iso 0.5) at trace grid, RDP 0.6,
//     integer coords, fill white, stroke 4, below the strokes.
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const T = require('./trace.cjs');

export function resizeFloat(src, w, h, W, H) {
  // bilinear (pixel-centre aligned)
  const out = new Float32Array(W * H);
  const sx = w / W, sy = h / H;
  for (let y = 0; y < H; y++) {
    const fy = Math.min(h - 1, Math.max(0, (y + 0.5) * sy - 0.5)), y0 = Math.floor(fy), y1 = Math.min(h - 1, y0 + 1), ty = fy - y0;
    for (let x = 0; x < W; x++) {
      const fx = Math.min(w - 1, Math.max(0, (x + 0.5) * sx - 0.5)), x0 = Math.floor(fx), x1 = Math.min(w - 1, x0 + 1), tx = fx - x0;
      out[y * W + x] = (src[y0 * w + x0] * (1 - tx) + src[y0 * w + x1] * tx) * (1 - ty) + (src[y1 * w + x0] * (1 - tx) + src[y1 * w + x1] * tx) * ty;
    }
  }
  return out;
}

function maxFilter(src, w, h, r) {
  if (r <= 0) return src;
  const tmp = new Float32Array(w * h), out = new Float32Array(w * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let m = 0; for (let d = -r; d <= r; d++) { const X = x + d; if (X >= 0 && X < w && src[y * w + X] > m) m = src[y * w + X]; }
    tmp[y * w + x] = m;
  }
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let m = 0; for (let d = -r; d <= r; d++) { const Y = y + d; if (Y >= 0 && Y < h && tmp[Y * w + x] > m) m = tmp[Y * w + x]; }
    out[y * w + x] = m;
  }
  return out;
}

function hysteresis(ink, w, h, high, low) {
  const out = new Uint8Array(w * h), st = [];
  for (let i = 0; i < w * h; i++) if (ink[i] >= high) { out[i] = 1; st.push(i); }
  while (st.length) {
    const i = st.pop(), x = i % w, y = (i / w) | 0;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
      const X = x + dx, Y = y + dy; if (X < 0 || Y < 0 || X >= w || Y >= h) continue;
      const j = Y * w + X; if (!out[j] && ink[j] >= low) { out[j] = 1; st.push(j); }
    }
  }
  return out;
}

function removeSmall(bin, w, h, minArea) {
  if (minArea <= 1) return bin;
  const lab = new Int32Array(w * h), st = [];
  let id = 0;
  for (let s = 0; s < w * h; s++) {
    if (!bin[s] || lab[s]) continue;
    id++; const comp = [s]; lab[s] = id; st.push(s);
    while (st.length) {
      const i = st.pop(), x = i % w, y = (i / w) | 0;
      for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
        const X = x + dx, Y = y + dy; if (X < 0 || Y < 0 || X >= w || Y >= h) continue;
        const j = Y * w + X; if (bin[j] && !lab[j]) { lab[j] = id; st.push(j); comp.push(j); }
      }
    }
    if (comp.length < minArea) for (const i of comp) bin[i] = 0;
  }
  return bin;
}

/**
 * @param ink Float32Array 0..1 (1 = line), size w*h (any resolution, any aspect)
 * @param outW,outH final canvas (2400 long side, photo aspect)
 * @param P params; opts.mask Uint8Array (0..255) + maskW/maskH; opts.gate Float32Array + gateW/gateH
 */
export function vectorize(ink, w, h, outW, outH, P, opts = {}) {
  const TL = P.traceLong;
  const W = outW >= outH ? TL : Math.round((TL * outW) / outH), H = outW >= outH ? Math.round((TL * outH) / outW) : TL;
  let m = resizeFloat(ink, w, h, W, H);
  if (P.bgSigma > 0) {
    // local background removal: m = max(0, m - gaussianBlur(m, bgSigma)) (removes gray
    // backgrounds/gradients; solid fills become their outlines)
    const bg = T.gaussianBlur(m, W, H, P.bgSigma);
    for (let i = 0; i < W * H; i++) m[i] = Math.max(0, m[i] - bg[i]);
  }
  if (opts.gate) {
    const g = maxFilter(resizeFloat(opts.gate, opts.gateW, opts.gateH, W, H), W, H, P.gateRadius);
    for (let i = 0; i < W * H; i++) if (g[i] < P.gateThresh) m[i] = 0;
  }
  if (P.ridge) {
    // ridge non-maximum suppression: smooth (ridgeSigma), Hessian per pixel, normal n = eigenvector
    // of the most negative eigenvalue; keep a pixel only if its value >= both neighbours at +-n
    // (bilinear) and the eigenvalue is negative. Suppressed pixels get 0, so hysteresis then runs on
    // 1-px centre lines (no blobs from thick or doubled strokes).
    const s = P.ridgeSigma > 0 ? T.gaussianBlur(m, W, H, P.ridgeSigma) : m;
    const at = (x, y) => {
      x = Math.min(W - 1.001, Math.max(0, x)); y = Math.min(H - 1.001, Math.max(0, y));
      const x0 = Math.floor(x), y0 = Math.floor(y), tx = x - x0, ty = y - y0, i = y0 * W + x0;
      return (s[i] * (1 - tx) + s[i + 1] * tx) * (1 - ty) + (s[i + W] * (1 - tx) + s[i + W + 1] * tx) * ty;
    };
    const r = new Float32Array(W * H);
    for (let y = 1; y < H - 1; y++) for (let x = 1; x < W - 1; x++) {
      const i = y * W + x, c = s[i];
      const dxx = s[i + 1] - 2 * c + s[i - 1], dyy = s[i + W] - 2 * c + s[i - W];
      const dxy = (s[i + W + 1] - s[i + W - 1] - s[i - W + 1] + s[i - W - 1]) / 4;
      const tr = dxx + dyy, det = dxx * dyy - dxy * dxy, disc = Math.sqrt(Math.max(0, tr * tr / 4 - det));
      const l1 = tr / 2 - disc; // most negative eigenvalue
      if (l1 >= 0) continue;
      let nx = dxy, ny = l1 - dxx; if (Math.abs(nx) + Math.abs(ny) < 1e-9) { nx = l1 - dyy; ny = dxy; }
      const nl = Math.hypot(nx, ny) || 1; nx /= nl; ny /= nl;
      if (c >= at(x + nx, y + ny) && c >= at(x - nx, y - ny)) r[i] = m[i];
    }
    m = r;
  }
  let bin = hysteresis(m, W, H, P.high, P.low);
  let maskT = null;
  if (opts.mask) {
    const mf = new Float32Array(opts.mask.length); for (let i = 0; i < mf.length; i++) mf[i] = opts.mask[i] / 255;
    const mr = resizeFloat(mf, opts.maskW, opts.maskH, W, H);
    maskT = new Uint8Array(W * H); for (let i = 0; i < W * H; i++) maskT[i] = mr[i] >= 0.5 ? 1 : 0;
    const md = P.maskDilate > 0 ? T.dilate(maskT, W, H, P.maskDilate) : maskT;
    for (let i = 0; i < W * H; i++) if (!md[i]) bin[i] = 0;
  }
  // clear 1px border (thinning needs it)
  for (let x = 0; x < W; x++) bin[x] = bin[(H - 1) * W + x] = 0;
  for (let y = 0; y < H; y++) bin[y * W] = bin[y * W + W - 1] = 0;
  bin = removeSmall(bin, W, H, P.minArea);
  // no-reference quality stats (for best-of-N): share of ink in thick fills (pixels whose
  // 5x5 neighbourhood is all ink) and, below, share of short strokes.
  let inkN = 0, fillN = 0;
  for (let y = 2; y < H - 2; y++) for (let x = 2; x < W - 2; x++) {
    const i = y * W + x; if (!bin[i]) continue; inkN++;
    let all = 1; for (let dy = -2; dy <= 2 && all; dy++) for (let dx = -2; dx <= 2; dx++) if (!bin[i + dy * W + dx]) { all = 0; break; }
    fillN += all;
  }
  const sk = T.thin(bin, W, H);
  let lines = T.traceSkeleton(sk, W, H);
  lines = T.linkGaps(lines, P.linkGap);
  lines = lines.filter((l) => {
    const len = T.polyLen(l.pts);
    if (l.startNode && l.endNode) return len >= 2;
    if (l.startNode || l.endNode) return len >= P.spurLen;
    return len >= P.minLen;
  });
  if (P.texSigma > 0) {
    // texture suppression: skeleton density D = gaussianBlur(skeleton after filtering, texSigma).
    // A stroke shorter than texLen whose mean D exceeds texDens is treated as texture and dropped.
    // Iterated texIter times (density recomputed each time).
    for (let it = 0; it < (P.texIter || 1); it++) {
      const sk2 = new Float32Array(W * H);
      for (const l of lines) for (const [x, y] of l.pts) sk2[y * W + x] = 1;
      const D = T.gaussianBlur(sk2, W, H, P.texSigma);
      lines = lines.filter((l) => {
        if (T.polyLen(l.pts) >= P.texLen) return true;
        let s = 0; for (const [x, y] of l.pts) s += D[y * W + x];
        return s / l.pts.length < P.texDens;
      });
    }
  }
  const sx = outW / W, sy = outH / H;
  const shortThr = 0.01 * Math.hypot(W, H);
  const shortFrac = lines.length ? lines.filter((l) => T.polyLen(l.pts) < shortThr).length / lines.length : 0;
  // fitPolyline formats with fmt(v) for both axes; we scale in a pre-pass instead.
  const fmt = (v) => String(Math.round(v * 100) / 100);
  const paths = [];
  let totalLen = 0;
  for (const l of lines) {
    const pts = l.pts.map((p) => [(p[0] + 0.5) * sx - 0.5, (p[1] + 0.5) * sy - 0.5]);
    totalLen += T.polyLen(pts);
    const d = T.fitPolyline(pts, { closed: l.closed, error: P.fitError * sx, smoothSigma: P.smoothSigma * sx, fmt });
    if (d) paths.push(d);
  }
  let outline = '';
  if (maskT && P.outline) {
    const loops = T.maskContours(maskT, W, H);
    const parts = [];
    for (const loop of loops) {
      const simp = T.rdpClosed(loop, 0.6);
      if (simp.length < 3) continue;
      parts.push('M ' + simp.map((p) => `${Math.round((p[0] + 0.5) * sx)},${Math.round((p[1] + 0.5) * sy)}`).join(' L ') + ' Z');
    }
    outline = parts.join(' ');
  }
  let svg = '<?xml version="1.0" ?>\n';
  svg += `<svg xmlns="http://www.w3.org/2000/svg" xmlns:ev="http://www.w3.org/2001/xml-events" xmlns:xlink="http://www.w3.org/1999/xlink" baseProfile="full" height="${outH}.0" version="1.1" viewBox="0 0 ${outW}.0 ${outH}.0" width="${outW}.0">`;
  if (outline) svg += `<g id="subject-outline"><path d="${outline}" fill="white" fill-rule="evenodd" stroke="black" stroke-width="4"/></g>`;
  svg += '<defs/>\n';
  for (const d of paths) svg += `<path d="${d}" fill="none" stroke="black" stroke-width="1.2"/>\n`;
  svg += '</svg>\n';
  const diag = Math.hypot(outW, outH);
  return { svg, stats: { fillFrac: inkN ? fillN / inkN : 0, shortFrac, paths: paths.length, density: totalLen / diag, traceW: W, traceH: H } };
}
