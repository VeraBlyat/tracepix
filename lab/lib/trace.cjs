'use strict';
// Copied verbatim from server/lib/engine.js, image.js (gaussianBlur) and curves.js so the lab is self-contained.
function gaussianBlur(src, w, h, sigma) {
  if (sigma <= 0) return Float32Array.from(src);
  const rad = Math.max(1, Math.ceil(sigma * 3));
  const k = new Float32Array(rad * 2 + 1);
  let s = 0;
  for (let i = -rad; i <= rad; i++) { k[i + rad] = Math.exp(-(i * i) / (2 * sigma * sigma)); s += k[i + rad]; }
  for (let i = 0; i < k.length; i++) k[i] /= s;
  const tmp = new Float32Array(w * h), out = new Float32Array(w * h);
  for (let y = 0; y < h; y++) {
    const row = y * w;
    for (let x = 0; x < w; x++) {
      let a = 0;
      for (let j = -rad; j <= rad; j++) {
        let xx = x + j; if (xx < 0) xx = -xx; else if (xx >= w) xx = 2 * w - xx - 2;
        if (xx < 0) xx = 0;
        a += src[row + xx] * k[j + rad];
      }
      tmp[row + x] = a;
    }
  }
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      let a = 0;
      for (let j = -rad; j <= rad; j++) {
        let yy = y + j; if (yy < 0) yy = -yy; else if (yy >= h) yy = 2 * h - yy - 2;
        if (yy < 0) yy = 0;
        a += tmp[yy * w + x] * k[j + rad];
      }
      out[y * w + x] = a;
    }
  }
  return out;
}

function morph(m, w, h, r, isDilate) {
  const tmp = new Uint8Array(w * h), out = new Uint8Array(w * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let v = isDilate ? 0 : 1;
    for (let k = -r; k <= r; k++) {
      const xx = x + k; const s = xx < 0 || xx >= w ? (isDilate ? 0 : 1) : m[y * w + xx];
      if (isDilate ? s : !s) { v = isDilate ? 1 : 0; break; }
    }
    tmp[y * w + x] = v;
  }
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let v = isDilate ? 0 : 1;
    for (let k = -r; k <= r; k++) {
      const yy = y + k; const s = yy < 0 || yy >= h ? (isDilate ? 0 : 1) : tmp[yy * w + x];
      if (isDilate ? s : !s) { v = isDilate ? 1 : 0; break; }
    }
    out[y * w + x] = v;
  }
  return out;
}
const dilate = (m, w, h, r) => morph(m, w, h, r, true);
const erode = (m, w, h, r) => morph(m, w, h, r, false);
/** Marching squares on a blurred mask -> closed sub-pixel contours. */
function maskContours(mask, w, h) {
  // Pad by one pixel so contours always close.
  const PAD = 4; // lab fix: 1 px was not enough (blur replicates edges, contours touching the border never closed)
  const W = w + 2 * PAD, H = h + 2 * PAD;
  const f = new Float32Array(W * H);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) f[(y + PAD) * W + x + PAD] = mask[y * w + x];
  const v = gaussianBlur(f, W, H, 1.2);
  const iso = 0.5 + 1e-4; // off-centre so no sample sits exactly on the level
  // Crossing points are identified by the grid edge they lie on (not by
  // their coordinates), so near-coincident points can never be confused.
  const segs = new Map(); // start edge id -> [startPt, endPt, endId]
  const interp = (x0, y0, v0, x1, y1, v1) => {
    const t = (iso - v0) / (v1 - v0);
    return [x0 + (x1 - x0) * t, y0 + (y1 - y0) * t];
  };
  const edges = [];
  for (let y = 0; y < H - 1; y++) for (let x = 0; x < W - 1; x++) {
    const a = v[y * W + x], b = v[y * W + x + 1], c = v[(y + 1) * W + x + 1], d = v[(y + 1) * W + x];
    const idx = (a > iso ? 8 : 0) | (b > iso ? 4 : 0) | (c > iso ? 2 : 0) | (d > iso ? 1 : 0);
    if (idx === 0 || idx === 15) continue;
    const top = () => [interp(x, y, a, x + 1, y, b), (y * W + x) * 2];
    const bottom = () => [interp(x, y + 1, d, x + 1, y + 1, c), ((y + 1) * W + x) * 2];
    const left = () => [interp(x, y, a, x, y + 1, d), (y * W + x) * 2 + 1];
    const right = () => [interp(x + 1, y, b, x + 1, y + 1, c), (y * W + x + 1) * 2 + 1];
    // Oriented so that the inside (value > iso) is on a consistent side.
    switch (idx) {
      case 1: edges.push([left(), bottom()]); break;
      case 2: edges.push([bottom(), right()]); break;
      case 3: edges.push([left(), right()]); break;
      case 4: edges.push([right(), top()]); break;
      case 5: edges.push([left(), top()]); edges.push([right(), bottom()]); break;
      case 6: edges.push([bottom(), top()]); break;
      case 7: edges.push([left(), top()]); break;
      case 8: edges.push([top(), left()]); break;
      case 9: edges.push([top(), bottom()]); break;
      case 10: edges.push([top(), right()]); edges.push([bottom(), left()]); break;
      case 11: edges.push([top(), right()]); break;
      case 12: edges.push([right(), left()]); break;
      case 13: edges.push([right(), bottom()]); break;
      case 14: edges.push([bottom(), left()]); break;
    }
  }
  // lab fix: saddle cells can emit two segments from the same grid edge; keep a list per edge
  for (const [[p0, id0], [p1, id1]] of edges) { if (!segs.has(id0)) segs.set(id0, []); segs.get(id0).push([p0, p1, id1]); }
  const loops = [];
  const used = new Set();
  const usedSeg = new Set();
  const take = (k) => { const l = segs.get(k); if (!l) return null; for (const s of l) if (!usedSeg.has(s)) return s; return null; };
  for (const [k0] of segs) {
    let e = take(k0);
    while (e) {
      const loop = [];
      let k = k0;
      while (e && !usedSeg.has(e)) {
        usedSeg.add(e);
        loop.push([e[0][0] - PAD, e[0][1] - PAD]);
        k = e[2];
        e = take(k);
      }
      if (loop.length > 8 && k === k0) loops.push(loop);
      e = take(k0);
    }
  }
  return loops;
}

// ---------------------------------------------------------------- thinning
function thin(img, w, h) {
  // Zhang-Suen
  const n = w * h;
  let changed = true;
  const del = [];
  const P = (i) => img[i];
  while (changed) {
    changed = false;
    for (let pass = 0; pass < 2; pass++) {
      del.length = 0;
      for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
        const i = y * w + x;
        if (!img[i]) continue;
        const p2 = P(i - w), p3 = P(i - w + 1), p4 = P(i + 1), p5 = P(i + w + 1), p6 = P(i + w), p7 = P(i + w - 1), p8 = P(i - 1), p9 = P(i - w - 1);
        const B = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
        if (B < 2 || B > 6) continue;
        const A = (!p2 && p3) + (!p3 && p4) + (!p4 && p5) + (!p5 && p6) + (!p6 && p7) + (!p7 && p8) + (!p8 && p9) + (!p9 && p2);
        if (A !== 1) continue;
        if (pass === 0) { if (p2 * p4 * p6 || p4 * p6 * p8) continue; }
        else { if (p2 * p4 * p8 || p2 * p6 * p8) continue; }
        del.push(i);
      }
      for (const i of del) img[i] = 0;
      if (del.length) changed = true;
    }
  }
  // Remove staircase corners: a pixel whose 4-neighbours form an L is redundant.
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const i = y * w + x;
    if (!img[i]) continue;
    const N = img[i - w], S = img[i + w], E = img[i + 1], Wt = img[i - 1];
    if ((N && E && !img[i + w - 1] && !S && !Wt) || (N && Wt && !img[i + w + 1] && !S && !E) ||
        (S && E && !img[i - w - 1] && !N && !Wt) || (S && Wt && !img[i - w + 1] && !N && !E)) img[i] = 0;
  }
  return img;
}

// ---------------------------------------------------------------- tracing
const NB = [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]];

function traceSkeleton(img, w, h) {
  const n = w * h;
  const deg = new Uint8Array(n);
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const i = y * w + x; if (!img[i]) continue;
    let d = 0; for (const [dx, dy] of NB) if (img[i + dy * w + dx]) d++;
    deg[i] = d;
  }
  const isNode = (i) => deg[i] !== 2; // endpoint or junction
  const visitedEdge = new Set();
  const ek = (a, b) => (a < b ? a * n + b : b * n + a);
  const lines = [];
  const walk = (start, next) => {
    const pts = [start, next];
    visitedEdge.add(ek(start, next));
    let prev = start, cur = next;
    while (!isNode(cur)) {
      let nx = -1;
      const x = cur % w, y = (cur / w) | 0;
      // prefer 4-neighbours
      for (const order of [[0, 2, 4, 6], [1, 3, 5, 7]]) {
        for (const k of order) {
          const j = (y + NB[k][1]) * w + x + NB[k][0];
          if (j !== prev && img[j] && !visitedEdge.has(ek(cur, j))) { nx = j; break; }
        }
        if (nx >= 0) break;
      }
      if (nx < 0) break;
      visitedEdge.add(ek(cur, nx));
      pts.push(nx); prev = cur; cur = nx;
      if (cur === start) break;
    }
    return { pts: pts.map((i) => [i % w, (i / w) | 0]), startNode: deg[start] >= 3, endNode: deg[cur] >= 3, closed: cur === start };
  };
  for (let i = 0; i < n; i++) {
    if (!img[i] || !isNode(i)) continue;
    const x = i % w, y = (i / w) | 0;
    for (const [dx, dy] of NB) {
      const j = (y + dy) * w + x + dx;
      if (img[j] && !visitedEdge.has(ek(i, j))) lines.push(walk(i, j));
    }
  }
  // Remaining pure loops
  for (let i = 0; i < n; i++) {
    if (!img[i] || deg[i] !== 2) continue;
    const x = i % w, y = (i / w) | 0;
    for (const [dx, dy] of NB) {
      const j = (y + dy) * w + x + dx;
      if (img[j] && !visitedEdge.has(ek(i, j))) { const l = walk(i, j); l.closed = true; lines.push(l); break; }
    }
  }
  return lines;
}

function polyLen(p) { let s = 0; for (let i = 1; i < p.length; i++) s += Math.hypot(p[i][0] - p[i - 1][0], p[i][1] - p[i - 1][1]); return s; }

/** Join free line ends that nearly touch and point at each other. */
function linkGaps(lines, maxGap) {
  const dirAt = (p, atEnd) => {
    const k = Math.min(p.length - 1, 6);
    const a = atEnd ? p[p.length - 1] : p[0], b = atEnd ? p[p.length - 1 - k] : p[k];
    const dx = a[0] - b[0], dy = a[1] - b[1], m = Math.hypot(dx, dy) || 1;
    return [dx / m, dy / m]; // outward direction
  };
  let merged = true;
  let L = lines.filter((l) => !l.closed);
  const closed = lines.filter((l) => l.closed);
  let guard = 0;
  while (merged && guard++ < 6) {
    merged = false;
    const ends = [];
    L.forEach((l, li) => {
      if (!l.startNode) ends.push({ li, atEnd: false, p: l.pts[0], d: dirAt(l.pts, false) });
      if (!l.endNode) ends.push({ li, atEnd: true, p: l.pts[l.pts.length - 1], d: dirAt(l.pts, true) });
    });
    const cell = maxGap, grid = new Map();
    const gk = (x, y) => `${Math.floor(x / cell)},${Math.floor(y / cell)}`;
    ends.forEach((e, ei) => { const k = gk(e.p[0], e.p[1]); if (!grid.has(k)) grid.set(k, []); grid.get(k).push(ei); });
    const cands = [];
    ends.forEach((e, ei) => {
      const cx = Math.floor(e.p[0] / cell), cy = Math.floor(e.p[1] / cell);
      for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
        for (const fj of grid.get(`${cx + dx},${cy + dy}`) || []) {
          if (fj <= ei) continue;
          const f = ends[fj];
          if (f.li === e.li) continue;
          const vx = f.p[0] - e.p[0], vy = f.p[1] - e.p[1], dist = Math.hypot(vx, vy);
          if (dist > maxGap) continue;
          // e's outward dir should point toward f, f's outward dir toward e, and they should oppose.
          const opp = -(e.d[0] * f.d[0] + e.d[1] * f.d[1]);
          if (opp < 0.6) continue;
          if (dist > 1.5) {
            const t1 = (e.d[0] * vx + e.d[1] * vy) / dist, t2 = -(f.d[0] * vx + f.d[1] * vy) / dist;
            if (t1 < 0.5 || t2 < 0.5) continue;
          }
          cands.push({ ei, fj, score: dist * (2 - opp) });
        }
      }
    });
    cands.sort((a, b) => a.score - b.score);
    const usedLine = new Set();
    const out = [];
    const consumed = new Set();
    for (const c of cands) {
      const e = ends[c.ei], f = ends[c.fj];
      if (usedLine.has(e.li) || usedLine.has(f.li)) continue;
      usedLine.add(e.li); usedLine.add(f.li);
      const a = L[e.li], b = L[f.li];
      const ap = e.atEnd ? a.pts : a.pts.slice().reverse();
      const bp = f.atEnd ? b.pts.slice().reverse() : b.pts;
      const aStartNode = e.atEnd ? a.startNode : a.endNode;
      const bEndNode = f.atEnd ? b.startNode : b.endNode;
      out.push({ pts: ap.concat(bp), startNode: aStartNode, endNode: bEndNode, closed: false });
      consumed.add(e.li); consumed.add(f.li);
      merged = true;
    }
    L = L.filter((_, i) => !consumed.has(i)).concat(out);
  }
  return L.concat(closed);
}

function rdp(pts, eps) {
  if (pts.length < 3) return pts.slice();
  const keep = new Uint8Array(pts.length); keep[0] = keep[pts.length - 1] = 1;
  const stack = [[0, pts.length - 1]];
  while (stack.length) {
    const [a, b] = stack.pop();
    const [ax, ay] = pts[a], [bx, by] = pts[b];
    const dx = bx - ax, dy = by - ay, L = Math.hypot(dx, dy) || 1e-9;
    let md = -1, mi = -1;
    for (let i = a + 1; i < b; i++) {
      const d = Math.abs((pts[i][0] - ax) * dy - (pts[i][1] - ay) * dx) / L;
      if (d > md) { md = d; mi = i; }
    }
    if (md > eps) { keep[mi] = 1; stack.push([a, mi], [mi, b]); }
  }
  return pts.filter((_, i) => keep[i]);
}
function rdpClosed(loop, eps) {
  // split at the point farthest from the first one
  let far = 0, fd = -1;
  for (let i = 0; i < loop.length; i++) { const d = Math.hypot(loop[i][0] - loop[0][0], loop[i][1] - loop[0][1]); if (d > fd) { fd = d; far = i; } }
  const a = rdp(loop.slice(0, far + 1), eps), b = rdp(loop.slice(far).concat([loop[0]]), eps);
  return a.concat(b.slice(1, -1));
}

const add = (a, b) => [a[0] + b[0], a[1] + b[1]];
const sub = (a, b) => [a[0] - b[0], a[1] - b[1]];
const mul = (a, s) => [a[0] * s, a[1] * s];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1];
const len = (a) => Math.hypot(a[0], a[1]);
const norm = (a) => { const l = len(a) || 1e-12; return [a[0] / l, a[1] / l]; };

function smoothPoints(pts, sigma, closed) {
  const n = pts.length;
  if (n < 3 || sigma <= 0) return pts.map((p) => p.slice());
  const rad = Math.ceil(sigma * 2.5);
  const k = []; for (let i = -rad; i <= rad; i++) k.push(Math.exp(-(i * i) / (2 * sigma * sigma)));
  const out = [];
  for (let i = 0; i < n; i++) {
    if (!closed && (i === 0 || i === n - 1)) { out.push(pts[i].slice()); continue; }
    // shrink window near open ends so endpoints don't get dragged
    const r = closed ? rad : Math.min(rad, i, n - 1 - i);
    let sx = 0, sy = 0, sw = 0;
    for (let j = -r; j <= r; j++) {
      let idx = i + j;
      if (closed) idx = ((idx % n) + n) % n;
      const wgt = k[j + rad];
      sx += pts[idx][0] * wgt; sy += pts[idx][1] * wgt; sw += wgt;
    }
    out.push([sx / sw, sy / sw]);
  }
  return out;
}

/** Indices of sharp corners (turning angle over a window > threshold, local max). */
function findCorners(pts, closed, win = 5, thresholdDeg = 55) {
  const n = pts.length, ang = new Float32Array(n);
  const thr = (thresholdDeg * Math.PI) / 180;
  for (let i = 0; i < n; i++) {
    let a = i - win, b = i + win;
    if (closed) { a = (a + n) % n; b = b % n; } else if (a < 0 || b >= n) continue;
    const v1 = sub(pts[i], pts[a]), v2 = sub(pts[b], pts[i]);
    if (len(v1) < 1e-6 || len(v2) < 1e-6) continue;
    const c = dot(norm(v1), norm(v2));
    ang[i] = Math.acos(Math.max(-1, Math.min(1, c)));
  }
  const corners = [];
  for (let i = 0; i < n; i++) {
    if (ang[i] < thr) continue;
    let isMax = true;
    for (let j = -win; j <= win && isMax; j++) {
      if (!j) continue;
      let k = i + j; if (closed) k = (k + n) % n; else if (k < 0 || k >= n) continue;
      if (ang[k] > ang[i] || (ang[k] === ang[i] && k < i)) isMax = false;
    }
    if (isMax) corners.push(i);
  }
  return corners;
}

// ---------------------------------------------------------------- Schneider
function bezierPt(b, t) {
  const mt = 1 - t;
  return [
    mt * mt * mt * b[0][0] + 3 * mt * mt * t * b[1][0] + 3 * mt * t * t * b[2][0] + t * t * t * b[3][0],
    mt * mt * mt * b[0][1] + 3 * mt * mt * t * b[1][1] + 3 * mt * t * t * b[2][1] + t * t * t * b[3][1],
  ];
}
function bezierD1(b, t) {
  const mt = 1 - t;
  return [
    3 * mt * mt * (b[1][0] - b[0][0]) + 6 * mt * t * (b[2][0] - b[1][0]) + 3 * t * t * (b[3][0] - b[2][0]),
    3 * mt * mt * (b[1][1] - b[0][1]) + 6 * mt * t * (b[2][1] - b[1][1]) + 3 * t * t * (b[3][1] - b[2][1]),
  ];
}
function bezierD2(b, t) {
  const mt = 1 - t;
  return [
    6 * mt * (b[2][0] - 2 * b[1][0] + b[0][0]) + 6 * t * (b[3][0] - 2 * b[2][0] + b[1][0]),
    6 * mt * (b[2][1] - 2 * b[1][1] + b[0][1]) + 6 * t * (b[3][1] - 2 * b[2][1] + b[1][1]),
  ];
}

function chordParams(pts, first, last) {
  const u = [0];
  for (let i = first + 1; i <= last; i++) u.push(u[u.length - 1] + len(sub(pts[i], pts[i - 1])));
  const tot = u[u.length - 1] || 1;
  return u.map((v) => v / tot);
}

function generateBezier(pts, first, last, u, t1, t2) {
  const p0 = pts[first], p3 = pts[last];
  let c00 = 0, c01 = 0, c11 = 0, x0 = 0, x1 = 0;
  for (let i = 0; i < u.length; i++) {
    const t = u[i], mt = 1 - t;
    const b0 = mt * mt * mt, b1 = 3 * mt * mt * t, b2 = 3 * mt * t * t, b3 = t * t * t;
    const a1 = mul(t1, b1), a2 = mul(t2, b2);
    c00 += dot(a1, a1); c01 += dot(a1, a2); c11 += dot(a2, a2);
    const tmp = sub(pts[first + i], add(mul(p0, b0 + b1), mul(p3, b2 + b3)));
    x0 += dot(a1, tmp); x1 += dot(a2, tmp);
  }
  const det = c00 * c11 - c01 * c01;
  let alpha1 = 0, alpha2 = 0;
  if (Math.abs(det) > 1e-12) {
    alpha1 = (x0 * c11 - c01 * x1) / det;
    alpha2 = (c00 * x1 - x0 * c01) / det;
  }
  const segLen = len(sub(p3, p0));
  const eps = 1e-6 * segLen;
  if (alpha1 < eps || alpha2 < eps || alpha1 > segLen * 2 || alpha2 > segLen * 2) {
    alpha1 = alpha2 = segLen / 3;
  }
  return [p0, add(p0, mul(t1, alpha1)), add(p3, mul(t2, alpha2)), p3];
}

function maxError(pts, first, last, bez, u) {
  let maxD = 0, split = Math.floor((first + last) / 2);
  for (let i = first + 1; i < last; i++) {
    const p = bezierPt(bez, u[i - first]);
    const d = (p[0] - pts[i][0]) ** 2 + (p[1] - pts[i][1]) ** 2;
    if (d >= maxD) { maxD = d; split = i; }
  }
  return [maxD, split];
}

function reparameterize(pts, first, last, u, bez) {
  return u.map((t, i) => {
    const p = pts[first + i];
    const d = sub(bezierPt(bez, t), p), d1 = bezierD1(bez, t), d2 = bezierD2(bez, t);
    const num = dot(d, d1), den = dot(d1, d1) + dot(d, d2);
    if (Math.abs(den) < 1e-12) return t;
    const nt = t - num / den;
    return Math.max(0, Math.min(1, nt));
  });
}

function fitCubic(pts, first, last, t1, t2, err2, out, depth = 0) {
  if (last - first === 1) {
    const d = len(sub(pts[last], pts[first])) / 3;
    out.push([pts[first], add(pts[first], mul(t1, d)), add(pts[last], mul(t2, d)), pts[last]]);
    return;
  }
  let u = chordParams(pts, first, last);
  let bez = generateBezier(pts, first, last, u, t1, t2);
  let [e, split] = maxError(pts, first, last, bez, u);
  if (e < err2) { out.push(bez); return; }
  if (e < err2 * 4) {
    for (let i = 0; i < 20; i++) {
      u = reparameterize(pts, first, last, u, bez);
      bez = generateBezier(pts, first, last, u, t1, t2);
      [e, split] = maxError(pts, first, last, bez, u);
      if (e < err2) { out.push(bez); return; }
    }
  }
  if (depth > 40) { out.push(bez); return; }
  split = Math.max(first + 1, Math.min(last - 1, split));
  const tc = norm(sub(pts[split - 1], pts[split + 1]));
  fitCubic(pts, first, split, t1, tc, err2, out, depth + 1);
  fitCubic(pts, split, last, mul(tc, -1), t2, err2, out, depth + 1);
}

function endTangent(pts, i, dir) {
  // averaged tangent over a few points, dir=+1 at start (pointing forward), -1 at end (pointing back)
  const n = pts.length, k = Math.min(3, n - 1);
  const a = pts[i], b = pts[i + dir * k];
  return norm(sub(b, a));
}

function isStraight(pts, tol) {
  const a = pts[0], b = pts[pts.length - 1];
  const d = sub(b, a), L = len(d);
  if (L < 1e-6) return false;
  for (const p of pts) if (Math.abs((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]) / L > tol) return false;
  return true;
}

function dedupe(pts) {
  const out = [pts[0]];
  for (let i = 1; i < pts.length; i++) if (len(sub(pts[i], out[out.length - 1])) > 0.3) out.push(pts[i]);
  return out;
}

/**
 * Fit a traced pixel polyline and return an SVG path "d" string (absolute
 * M / L / C commands, matching the original service's style).
 */
function fitPolyline(raw, { closed = false, error = 1.5, smoothSigma = 1.8, fmt = (v) => v.toFixed(2) } = {}) {
  let pts = raw.map((p) => [p[0] + 0.5, p[1] + 0.5]);
  if (closed && pts.length > 2 && pts[0][0] === pts[pts.length - 1][0] && pts[0][1] === pts[pts.length - 1][1]) pts.pop();
  if (pts.length < 2) return null;
  pts = dedupe(smoothPoints(pts, smoothSigma, closed));
  if (pts.length < 2) return null;

  // Split into pieces at corners
  let pieces;
  const corners = pts.length > 12 ? findCorners(pts, closed) : [];
  if (closed) {
    if (corners.length === 0) {
      pieces = [pts.concat([pts[0]])];
    } else {
      const rot = pts.slice(corners[0]).concat(pts.slice(0, corners[0]));
      const cs = corners.map((c) => (c - corners[0] + pts.length) % pts.length).concat([pts.length]);
      rot.push(rot[0]);
      pieces = [];
      for (let i = 0; i < cs.length - 1; i++) pieces.push(rot.slice(cs[i], cs[i + 1] + 1));
    }
  } else {
    const cs = [0, ...corners.filter((c) => c > 2 && c < pts.length - 3), pts.length - 1];
    pieces = [];
    for (let i = 0; i < cs.length - 1; i++) pieces.push(pts.slice(cs[i], cs[i + 1] + 1));
  }

  const P = (p) => `${fmt(p[0])},${fmt(p[1])}`;
  let d = `M ${P(pieces[0][0])}`;
  const err2 = error * error;
  for (const piece of pieces) {
    if (piece.length < 2) continue;
    if (piece.length <= 3 || isStraight(piece, Math.min(0.8, error * 0.5))) {
      d += ` L ${P(piece[piece.length - 1])}`;
      continue;
    }
    const segs = [];
    fitCubic(piece, 0, piece.length - 1, endTangent(piece, 0, 1), endTangent(piece, piece.length - 1, -1), err2, segs);
    for (const b of segs) {
      // collapse near-straight cubic to a line
      if (isStraight([b[0], b[1], b[2], b[3]], 0.25)) d += ` L ${P(b[3])}`;
      else d += ` C ${P(b[1])} ${P(b[2])} ${P(b[3])}`;
    }
  }
  if (closed) d += ' Z';
  return d;
}

module.exports = { gaussianBlur, morph, dilate, erode, maskContours, thin, traceSkeleton, polyLen, linkGaps, rdp, rdpClosed, fitPolyline, smoothPoints };
