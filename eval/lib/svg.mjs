// Minimal, dependency-free SVG reader for line drawings.
// Reads <path>, <line>, <polyline>, <polygon>, <rect>, <circle>, <ellipse>,
// follows <g> nesting (ids, transforms, inherited presentation attributes),
// parses path data into segments and flattens everything into polylines.

const NUM = /[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g;

export function parseAttrs(s) {
  const out = {};
  const re = /([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*("([^"]*)"|'([^']*)')/g;
  let m;
  while ((m = re.exec(s))) out[m[1]] = m[3] !== undefined ? m[3] : m[4];
  if (out.style) {
    for (const decl of out.style.split(';')) {
      const i = decl.indexOf(':');
      if (i > 0) out[decl.slice(0, i).trim()] = decl.slice(i + 1).trim();
    }
  }
  return out;
}

// ---- affine matrices [a b c d e f] ----
const I = [1, 0, 0, 1, 0, 0];
export function mul(m, n) {
  return [
    m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1],
    m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3],
    m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5],
  ];
}
export function parseTransform(t) {
  let m = I;
  if (!t) return m;
  const re = /(matrix|translate|scale|rotate|skewX|skewY)\s*\(([^)]*)\)/g;
  let r;
  while ((r = re.exec(t))) {
    const a = (r[2].match(NUM) || []).map(Number);
    let n = I;
    switch (r[1]) {
      case 'matrix': n = a.slice(0, 6); break;
      case 'translate': n = [1, 0, 0, 1, a[0] || 0, a[1] || 0]; break;
      case 'scale': n = [a[0], 0, 0, a.length > 1 ? a[1] : a[0], 0, 0]; break;
      case 'rotate': {
        const th = (a[0] * Math.PI) / 180, c = Math.cos(th), s = Math.sin(th);
        n = [c, s, -s, c, 0, 0];
        if (a.length >= 3) n = mul(mul([1, 0, 0, 1, a[1], a[2]], n), [1, 0, 0, 1, -a[1], -a[2]]);
        break;
      }
      case 'skewX': n = [1, 0, Math.tan((a[0] * Math.PI) / 180), 1, 0, 0]; break;
      case 'skewY': n = [1, Math.tan((a[0] * Math.PI) / 180), 0, 1, 0, 0]; break;
    }
    m = mul(m, n);
  }
  return m;
}
const apply = (m, x, y) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];

// ---- path data -> subpaths of segments (absolute coords) ----
// segment: {t:'L'|'C'|'Q'|'A', p0:[x,y], p1:[x,y], c1?, c2?, arc?}
export function parsePathD(d) {
  const toks = d.match(/[MmLlHhVvCcSsQqTtAaZz]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g) || [];
  const subs = [];
  let cur = null, x = 0, y = 0, sx = 0, sy = 0, cmd = '', i = 0;
  let lastC = null, lastQ = null; // reflected control points
  const num = () => Number(toks[i++]);
  const isNum = () => i < toks.length && !/^[A-Za-z]$/.test(toks[i]);
  const newSub = (px, py) => { cur = { segs: [], closed: false, start: [px, py], cmds: new Set() }; subs.push(cur); };
  while (i < toks.length) {
    if (/^[A-Za-z]$/.test(toks[i])) cmd = toks[i++];
    else if (!cmd) { i++; continue; }
    const rel = cmd === cmd.toLowerCase();
    const C = cmd.toUpperCase();
    if (C === 'Z') {
      if (cur) {
        cur.cmds.add('Z');
        if (x !== sx || y !== sy) cur.segs.push({ t: 'L', p0: [x, y], p1: [sx, sy], z: true });
        cur.closed = true;
      }
      x = sx; y = sy; lastC = lastQ = null;
      cmd = ''; // next must be a command
      continue;
    }
    if (!isNum()) { continue; }
    const ox = rel ? x : 0, oy = rel ? y : 0;
    if (C === 'M') {
      x = ox + num(); y = oy + num(); sx = x; sy = y;
      newSub(x, y); cur.cmds.add('M');
      cmd = rel ? 'l' : 'L'; lastC = lastQ = null;
      continue;
    }
    if (!cur) newSub(x, y);
    cur.cmds.add(C);
    const p0 = [x, y];
    if (C === 'L') { x = ox + num(); y = oy + num(); cur.segs.push({ t: 'L', p0, p1: [x, y] }); lastC = lastQ = null; }
    else if (C === 'H') { x = ox + num(); cur.segs.push({ t: 'L', p0, p1: [x, y] }); lastC = lastQ = null; }
    else if (C === 'V') { y = oy + num(); cur.segs.push({ t: 'L', p0, p1: [x, y] }); lastC = lastQ = null; }
    else if (C === 'C' || C === 'S') {
      let c1;
      if (C === 'C') c1 = [ox + num(), oy + num()];
      else c1 = lastC ? [2 * x - lastC[0], 2 * y - lastC[1]] : [x, y];
      const c2 = [ox + num(), oy + num()];
      x = ox + num(); y = oy + num();
      cur.segs.push({ t: 'C', p0, c1, c2, p1: [x, y] });
      lastC = c2; lastQ = null;
    } else if (C === 'Q' || C === 'T') {
      let c;
      if (C === 'Q') c = [ox + num(), oy + num()];
      else c = lastQ ? [2 * x - lastQ[0], 2 * y - lastQ[1]] : [x, y];
      x = ox + num(); y = oy + num();
      cur.segs.push({ t: 'Q', p0, c1: c, p1: [x, y] });
      lastQ = c; lastC = null;
    } else if (C === 'A') {
      const rx = num(), ry = num(), rot = num(), la = num(), sw = num();
      x = ox + num(); y = oy + num();
      cur.segs.push({ t: 'A', p0, p1: [x, y], arc: [rx, ry, rot, la, sw] });
      lastC = lastQ = null;
    } else { i++; }
  }
  return subs;
}

function arcPoints(p0, p1, [rx, ry, phiDeg, fa, fs], n) {
  // SVG arc endpoint -> center parameterisation (F.6.5)
  rx = Math.abs(rx); ry = Math.abs(ry);
  if (!rx || !ry) return [p1];
  const phi = (phiDeg * Math.PI) / 180, cp = Math.cos(phi), sp = Math.sin(phi);
  const dx = (p0[0] - p1[0]) / 2, dy = (p0[1] - p1[1]) / 2;
  const x1 = cp * dx + sp * dy, y1 = -sp * dx + cp * dy;
  let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
  if (lam > 1) { rx *= Math.sqrt(lam); ry *= Math.sqrt(lam); }
  let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
  let co = Math.sqrt(Math.max(0, num / (rx * rx * y1 * y1 + ry * ry * x1 * x1)));
  if (fa == fs) co = -co;
  const cxp = (co * rx * y1) / ry, cyp = (-co * ry * x1) / rx;
  const cx = cp * cxp - sp * cyp + (p0[0] + p1[0]) / 2, cy = sp * cxp + cp * cyp + (p0[1] + p1[1]) / 2;
  const ang = (ux, uy, vx, vy) => Math.atan2(ux * vy - uy * vx, ux * vx + uy * vy);
  const t1 = ang(1, 0, (x1 - cxp) / rx, (y1 - cyp) / ry);
  let dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
  if (!fs && dt > 0) dt -= 2 * Math.PI; else if (fs && dt < 0) dt += 2 * Math.PI;
  const out = [];
  for (let k = 1; k <= n; k++) {
    const t = t1 + (dt * k) / n;
    out.push([cx + rx * Math.cos(t) * cp - ry * Math.sin(t) * sp, cy + rx * Math.cos(t) * sp + ry * Math.sin(t) * cp]);
  }
  return out;
}

// Points of a segment after p0 (p0 excluded). step = max user-unit chord length.
export function segPoints(s, step = 2) {
  if (s.t === 'L') return [s.p1];
  const hull = s.t === 'C'
    ? dist(s.p0, s.c1) + dist(s.c1, s.c2) + dist(s.c2, s.p1)
    : s.t === 'Q' ? dist(s.p0, s.c1) + dist(s.c1, s.p1) : Math.PI * Math.max(s.arc[0], s.arc[1]);
  const n = Math.max(2, Math.min(512, Math.ceil(hull / step)));
  if (s.t === 'A') return arcPoints(s.p0, s.p1, s.arc, n);
  const out = [];
  for (let k = 1; k <= n; k++) {
    const t = k / n, u = 1 - t;
    if (s.t === 'C') {
      out.push([
        u * u * u * s.p0[0] + 3 * u * u * t * s.c1[0] + 3 * u * t * t * s.c2[0] + t * t * t * s.p1[0],
        u * u * u * s.p0[1] + 3 * u * u * t * s.c1[1] + 3 * u * t * t * s.c2[1] + t * t * t * s.p1[1],
      ]);
    } else {
      out.push([u * u * s.p0[0] + 2 * u * t * s.c1[0] + t * t * s.p1[0], u * u * s.p0[1] + 2 * u * t * s.c1[1] + t * t * s.p1[1]]);
    }
  }
  return out;
}
export const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1]);

export function segLength(s) {
  if (s.t === 'L') return dist(s.p0, s.p1);
  let L = 0, prev = s.p0;
  for (const p of segPoints(s, 1)) { L += dist(prev, p); prev = p; }
  return L;
}

// Is a curve segment visually straight? (control points within tol of chord)
export function segIsStraight(s, tol = 0.5) {
  if (s.t === 'L') return true;
  if (s.t === 'A') return false;
  const ctrl = s.t === 'C' ? [s.c1, s.c2] : [s.c1];
  const [ax, ay] = s.p0, [bx, by] = s.p1;
  const L = Math.hypot(bx - ax, by - ay) || 1e-9;
  return ctrl.every(([cx, cy]) => Math.abs((bx - ax) * (ay - cy) - (ax - cx) * (by - ay)) / L <= tol);
}

const INHERIT = ['stroke', 'stroke-width', 'fill', 'fill-rule', 'stroke-linecap', 'stroke-linejoin', 'opacity', 'stroke-opacity', 'display', 'visibility'];

function shapeToSubpaths(tag, a) {
  const n = (k) => Number(a[k] || 0);
  if (tag === 'path') return parsePathD(a.d || '');
  if (tag === 'line') return parsePathD(`M${n('x1')},${n('y1')} L${n('x2')},${n('y2')}`);
  if (tag === 'polyline' || tag === 'polygon') {
    const v = (a.points || '').match(NUM) || [];
    if (v.length < 4) return [];
    let d = `M${v[0]},${v[1]}`;
    for (let k = 2; k + 1 < v.length; k += 2) d += ` L${v[k]},${v[k + 1]}`;
    return parsePathD(tag === 'polygon' ? d + ' Z' : d);
  }
  if (tag === 'rect') {
    const x = n('x'), y = n('y'), w = n('width'), h = n('height');
    return parsePathD(`M${x},${y} H${x + w} V${y + h} H${x} Z`);
  }
  if (tag === 'circle' || tag === 'ellipse') {
    const cx = n('cx'), cy = n('cy'), rx = tag === 'circle' ? n('r') : n('rx'), ry = tag === 'circle' ? n('r') : n('ry');
    return parsePathD(`M${cx + rx},${cy} A${rx},${ry} 0 1 1 ${cx - rx},${cy} A${rx},${ry} 0 1 1 ${cx + rx},${cy} Z`);
  }
  return [];
}

// Parse a whole SVG document.
export function readSvg(text) {
  const rootM = text.match(/<svg\b([^>]*)>/);
  const root = rootM ? parseAttrs(rootM[1]) : {};
  let vb = root.viewBox ? root.viewBox.match(NUM).map(Number) : null;
  const w = parseFloat(root.width), h = parseFloat(root.height);
  if (!vb) vb = [0, 0, w || 100, h || 100];
  const doc = { width: root.width ?? null, height: root.height ?? null, viewBox: vb, rootAttrs: root, elements: [], groups: [], tagCounts: {} };

  const stack = [{ tag: 'svg', attrs: {}, m: I, ids: [], inh: {} }];
  const body = text.replace(/<!--[\s\S]*?-->/g, '').replace(/<(defs|clipPath|mask|symbol|style|metadata|title|desc)\b[^>]*\/>/g, '');
  const re = /<(\/?)([a-zA-Z][-a-zA-Z0-9:]*)\b([^>]*?)(\/?)>/g;
  let m, skipDepth = 0;
  while ((m = re.exec(body))) {
    const [, close, tag, attrStr, selfClose] = m;
    doc.tagCounts[(close ? '/' : '') + tag] = (doc.tagCounts[(close ? '/' : '') + tag] || 0) + (close ? 0 : 1);
    if (['defs', 'clipPath', 'mask', 'symbol', 'style', 'metadata', 'title', 'desc'].includes(tag)) {
      if (close) skipDepth = Math.max(0, skipDepth - 1); else if (!selfClose) skipDepth++;
      continue;
    }
    if (skipDepth) continue;
    if (close) { if (tag === 'g' || tag === 'svg' || tag === 'a') stack.pop(); continue; }
    const a = parseAttrs(attrStr);
    const parent = stack[stack.length - 1];
    const inh = { ...parent.inh };
    for (const k of INHERIT) if (a[k] !== undefined) inh[k] = a[k];
    const mat = mul(parent.m, parseTransform(a.transform));
    const ids = a.id ? [...parent.ids, a.id] : parent.ids;
    if (tag === 'g' || tag === 'a' || (tag === 'svg' && stack.length > 0)) {
      if (tag === 'g') doc.groups.push({ id: a.id || null, attrs: a, depth: stack.length });
      if (!selfClose) stack.push({ tag, attrs: a, m: mat, ids, inh });
      continue;
    }
    if (!['path', 'line', 'polyline', 'polygon', 'rect', 'circle', 'ellipse'].includes(tag)) continue;
    if (inh.display === 'none' || inh.visibility === 'hidden') continue;
    let subs = shapeToSubpaths(tag, a);
    if (mat !== I && mat.some((v, k) => v !== I[k])) {
      subs = subs.map((s) => ({
        ...s,
        start: apply(mat, ...s.start),
        segs: s.segs.map((g) => {
          // Affine maps of Béziers are exact; arcs are approximated via flattened points later.
          const t = (p) => (p ? apply(mat, ...p) : p);
          if (g.t === 'A') return { t: 'P', p0: t(g.p0), p1: t(g.p1), pts: segPoints(g, 2).map((p) => apply(mat, ...p)) };
          return { ...g, p0: t(g.p0), p1: t(g.p1), c1: t(g.c1), c2: t(g.c2) };
        }),
      }));
    }
    doc.elements.push({ tag, id: a.id || null, groupIds: ids, attrs: a, style: inh, subpaths: subs, scale: Math.sqrt(Math.abs(mat[0] * mat[3] - mat[1] * mat[2])) });
  }
  return doc;
}

// Flatten every element into polylines [[x,y],...] in user units.
export function toPolylines(doc, { step = 2, filter = null } = {}) {
  const out = [];
  for (const el of doc.elements) {
    if (filter && !filter(el)) continue;
    const st = el.style;
    const noStroke = (st.stroke === undefined || st.stroke === 'none');
    const noFill = st.fill === 'none';
    if (noStroke && noFill) continue; // invisible
    for (const s of el.subpaths) {
      const pts = [s.start];
      for (const g of s.segs) {
        if (g.t === 'P') pts.push(...g.pts); else pts.push(...segPoints(g, step));
      }
      if (pts.length > 1 || s.closed) out.push(pts);
    }
  }
  return out;
}
