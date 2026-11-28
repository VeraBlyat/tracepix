// Rasterisation of polylines into 1-px binary ink maps, Euclidean distance
// transforms and small image helpers.

// Fit-and-centre mapping from a source viewBox into a W x H canvas.
export function fitTransform(vb, W, H) {
  const [vx, vy, vw, vh] = vb;
  const s = Math.min(W / vw, H / vh);
  const ox = (W - vw * s) / 2, oy = (H - vh * s) / 2;
  return { s, map: (p) => [(p[0] - vx) * s + ox, (p[1] - vy) * s + oy] };
}

// Draw polylines as 1-px lines (DDA with sub-pixel steps). Returns Uint8Array (1 = ink).
export function rasterize(polys, W, H, map, width = 1) {
  const img = new Uint8Array(W * H);
  const r = Math.max(0, Math.round((width - 1) / 2));
  const plot = (x, y) => {
    const xi = Math.floor(x), yi = Math.floor(y);
    for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++) {
      const X = xi + dx, Y = yi + dy;
      if (X >= 0 && Y >= 0 && X < W && Y < H) img[Y * W + X] = 1;
    }
  };
  for (const poly of polys) {
    let prev = map(poly[0]);
    plot(prev[0], prev[1]);
    for (let k = 1; k < poly.length; k++) {
      const p = map(poly[k]);
      const n = Math.ceil(Math.max(Math.abs(p[0] - prev[0]), Math.abs(p[1] - prev[1])) * 2);
      for (let j = 1; j <= n; j++) plot(prev[0] + ((p[0] - prev[0]) * j) / n, prev[1] + ((p[1] - prev[1]) * j) / n);
      prev = p;
    }
  }
  return img;
}

// Felzenszwalb & Huttenlocher exact squared EDT. Returns Float32Array of distances
// (in pixels) to the nearest ink pixel; Infinity-like large values if no ink.
function edt1d(f, n, d, v, z) {
  let k = 0;
  v[0] = 0; z[0] = -1e20; z[1] = 1e20;
  for (let q = 1; q < n; q++) {
    let s = ((f[q] + q * q) - (f[v[k]] + v[k] * v[k])) / (2 * q - 2 * v[k]);
    while (s <= z[k]) { k--; s = ((f[q] + q * q) - (f[v[k]] + v[k] * v[k])) / (2 * q - 2 * v[k]); }
    k++; v[k] = q; z[k] = s; z[k + 1] = 1e20;
  }
  k = 0;
  for (let q = 0; q < n; q++) { while (z[k + 1] < q) k++; d[q] = (q - v[k]) * (q - v[k]) + f[v[k]]; }
}
export function distanceTransform(ink, W, H) {
  const INF = 1e12;
  const g = new Float64Array(W * H);
  for (let i = 0; i < W * H; i++) g[i] = ink[i] ? 0 : INF;
  const n = Math.max(W, H);
  const f = new Float64Array(n), d = new Float64Array(n), v = new Int32Array(n), z = new Float64Array(n + 1);
  for (let x = 0; x < W; x++) {
    for (let y = 0; y < H; y++) f[y] = g[y * W + x];
    edt1d(f, H, d, v, z);
    for (let y = 0; y < H; y++) g[y * W + x] = d[y];
  }
  const out = new Float32Array(W * H);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) f[x] = g[y * W + x];
    edt1d(f, W, d, v, z);
    for (let x = 0; x < W; x++) out[y * W + x] = Math.sqrt(d[x]);
  }
  return out;
}

export function countInk(ink) { let c = 0; for (let i = 0; i < ink.length; i++) c += ink[i]; return c; }

// Dilate a binary map by radius r (square), for display.
export function dilate(ink, W, H, r) {
  if (r <= 0) return ink;
  const tmp = new Uint8Array(W * H), out = new Uint8Array(W * H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    if (!ink[y * W + x]) continue;
    for (let dx = -r; dx <= r; dx++) { const X = x + dx; if (X >= 0 && X < W) tmp[y * W + X] = 1; }
  }
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    if (!tmp[y * W + x]) continue;
    for (let dy = -r; dy <= r; dy++) { const Y = y + dy; if (Y >= 0 && Y < H) out[Y * W + x] = 1; }
  }
  return out;
}

// Binary ink -> RGB buffer (black on white).
export function inkToRgb(ink, W, H, color = [0, 0, 0]) {
  const buf = Buffer.alloc(W * H * 3, 255);
  for (let i = 0; i < W * H; i++) if (ink[i]) { buf[i * 3] = color[0]; buf[i * 3 + 1] = color[1]; buf[i * 3 + 2] = color[2]; }
  return buf;
}

// Overlay: reference blue, ours red, both = dark purple.
export function overlayRgb(ref, ours, W, H) {
  const buf = Buffer.alloc(W * H * 3, 255);
  for (let i = 0; i < W * H; i++) {
    const a = ref[i], b = ours[i];
    if (a && b) { buf[i * 3] = 90; buf[i * 3 + 1] = 0; buf[i * 3 + 2] = 120; }
    else if (a) { buf[i * 3] = 30; buf[i * 3 + 1] = 90; buf[i * 3 + 2] = 255; }
    else if (b) { buf[i * 3] = 235; buf[i * 3 + 1] = 30; buf[i * 3 + 2] = 30; }
  }
  return buf;
}
