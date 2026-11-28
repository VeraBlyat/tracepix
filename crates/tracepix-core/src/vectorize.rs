//! Raster line art -> vector strokes.
//!
//! Steps (all lengths in trace-grid px, i.e. after resizing to `trace_long`; the
//! same parameterisation as the tuning lab's `lab/lib/vec.mjs`):
//!  1. ink map (0..1, 1 = black) resized to the trace grid (long side `trace_long`, bilinear).
//!  2. optional annotator gate (hybrid): ink is zeroed where the annotator ink map,
//!     max-filtered by `gate_radius`, is below `gate_threshold`.
//!  3. threshold: hysteresis (seed >= `ink_high`, grow 8-connected into >= `ink_low`),
//!     or a fixed grey `threshold` (0 = use hysteresis), or Otsu when `ink_high` <= 0.
//!  4. cutout: zero ink outside the subject mask dilated by `clip_margin`.
//!  5. drop 8-connected specks smaller than `min_area` px; fill pinholes.
//!  6. Zhang-Suen thinning + staircase removal; junction-aware graph tracing (adjacent
//!     junction pixels form one node); paths split at junctions (or chained through
//!     them along the straightest continuation if `join_through_junctions`).
//!  7. spur pruning (< `spur_len`), gap linking (`link_gap`), free strokes < `min_len` dropped.
//!  8. Gaussian point smoothing (`smooth_sigma`), corner split (55°, 5-pt window), RDP
//!     for straight runs, Schneider cubic fit (max error `fit_error`); near-straight -> L.
//!  9. coordinates scaled independently in x/y to the output canvas.

use std::collections::{HashMap, HashSet};

use image::{GrayImage, imageops::FilterType};

use crate::curves::{FitParams, Path, fit_polyline};
use crate::raster::{Bin, Pt, dilate, erode, gaussian_blur, otsu, poly_len, remove_small};

#[derive(Clone, Debug)]
pub struct VectorizeParams {
    /// Long side of the trace grid (px). 0 = keep the source size.
    pub trace_long: u32,
    /// Fixed grey threshold (darker = ink). 0 = use the hysteresis thresholds below.
    pub threshold: u8,
    /// Hysteresis thresholds on ink (0..1, 1 = black). `ink_high` <= 0 = Otsu.
    pub ink_high: f32,
    pub ink_low: f32,
    /// Specks smaller than this many pixels are removed.
    pub min_area: usize,
    /// Free-standing strokes (and closed loops) shorter than this are dropped.
    pub min_len: f32,
    /// Side branches shorter than this are pruned.
    pub spur_len: f32,
    /// Free line ends closer than this, pointing at each other, are joined.
    pub link_gap: f32,
    /// Maximum curve-fitting error.
    pub fit_error: f32,
    /// Gaussian smoothing of traced points.
    pub smooth_sigma: f32,
    /// Subject mask dilation before clipping (negative = erode).
    pub clip_margin: f32,
    /// Annotator gate: max-filter radius (< 0 = gate off) and minimum annotator ink.
    pub gate_radius: f32,
    pub gate_threshold: f32,
    /// Chain strokes straight through junctions (fewer, longer paths, nicer for CAD).
    /// Off = one path per junction-to-junction run (PixTrace reference style).
    pub join_through_junctions: bool,
    /// Turning angle (degrees) above which a corner is kept sharp.
    pub corner_deg: f32,
    /// Corner detection half-window (points).
    pub corner_window: usize,
    /// Texture suppression (0 sigma = off): strokes shorter than `texture_len` whose mean
    /// skeleton density (Gaussian blur, `texture_sigma`) exceeds `texture_density` are dropped.
    pub texture_sigma: f32,
    pub texture_len: f32,
    pub texture_density: f32,
    /// Ridge non-maximum suppression before hysteresis (Gaussian sigma; 0 = off).
    pub ridge_sigma: f32,
    /// Gap closing for dashed lines: max bridge length as a fraction of the trace-grid
    /// diagonal (0 = off) and max angle between the end tangents and the bridge.
    pub gap_close_frac: f32,
    pub gap_close_angle_deg: f32,
}

impl Default for VectorizeParams {
    fn default() -> Self {
        Self {
            trace_long: 1536,
            threshold: 0,
            ink_high: 0.5,
            ink_low: 0.3,
            min_area: 12,
            min_len: 20.0,
            spur_len: 10.0,
            link_gap: 7.0,
            fit_error: 1.6,
            smooth_sigma: 2.0,
            clip_margin: 3.0,
            gate_radius: -1.0,
            gate_threshold: 0.1,
            join_through_junctions: false,
            corner_deg: 55.0,
            corner_window: 5,
            texture_sigma: 0.0,
            texture_len: 40.0,
            texture_density: 0.12,
            ridge_sigma: 0.0,
            gap_close_frac: 0.0,
            gap_close_angle_deg: 30.0,
        }
    }
}

pub struct Vectorized {
    /// Strokes in output-canvas coordinates.
    pub paths: Vec<Path>,
    /// Ink bitmap after threshold and clean-up (trace grid).
    pub ink: Bin,
    pub skeleton: Bin,
    /// Trace grid size.
    pub trace_w: u32,
    pub trace_h: u32,
}

fn trace_dims(w: u32, h: u32, long: u32) -> (u32, u32) {
    if long == 0 {
        return (w, h);
    }
    let s = long as f64 / w.max(h) as f64;
    (((w as f64 * s).round() as u32).max(3), ((h as f64 * s).round() as u32).max(3))
}

/// Max filter (square, radius r) of a float map.
fn max_filter(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (x.saturating_sub(r), (x + r).min(w - 1));
            tmp[y * w + x] = src[y * w + a..=y * w + b].iter().copied().fold(0.0, f32::max);
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        let (a, b) = (y.saturating_sub(r), (y + r).min(h - 1));
        for x in 0..w {
            let mut m = 0f32;
            for yy in a..=b {
                m = m.max(tmp[yy * w + x]);
            }
            out[y * w + x] = m;
        }
    }
    out
}

/// Ridge non-maximum suppression (lab RESULTS.md §5 step 7.2): s = Gaussian(m, sigma);
/// Hessian by central differences; λ1 = tr/2 − sqrt(max(0, tr²/4 − det)); pixels with λ1 >= 0
/// are cleared; otherwise m is kept only if s is a maximum along the normal n (bilinear).
pub fn ridge_nms(m: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let s = gaussian_blur(m, w, h, sigma);
    let at = |x: f32, y: f32| -> f32 {
        let x = x.clamp(0.0, w as f32 - 1.001);
        let y = y.clamp(0.0, h as f32 - 1.001);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let i = y0 * w + x0;
        (s[i] * (1.0 - tx) + s[i + 1] * tx) * (1.0 - ty) + (s[i + w] * (1.0 - tx) + s[i + w + 1] * tx) * ty
    };
    let mut r = vec![0f32; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w - 1 {
            let i = y * w + x;
            if m[i] <= 0.0 {
                continue;
            }
            let c = s[i];
            let dxx = s[i + 1] - 2.0 * c + s[i - 1];
            let dyy = s[i + w] - 2.0 * c + s[i - w];
            let dxy = (s[i + w + 1] - s[i + w - 1] - s[i - w + 1] + s[i - w - 1]) / 4.0;
            let tr = dxx + dyy;
            let det = dxx * dyy - dxy * dxy;
            let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
            let l1 = tr / 2.0 - disc;
            if l1 >= 0.0 {
                continue;
            }
            let (mut nx, mut ny) = (dxy, l1 - dxx);
            if nx.abs() + ny.abs() < 1e-9 {
                nx = l1 - dyy;
                ny = dxy;
            }
            let nl = (nx * nx + ny * ny).sqrt().max(1e-12);
            nx /= nl;
            ny /= nl;
            let (xf, yf) = (x as f32, y as f32);
            if c >= at(xf + nx, yf + ny) && c >= at(xf - nx, yf - ny) {
                r[i] = m[i];
            }
        }
    }
    r
}

fn hysteresis(ink: &[f32], w: usize, h: usize, high: f32, low: f32) -> Bin {
    let mut out = Bin::new(w, h);
    let mut st: Vec<usize> = Vec::new();
    for (i, &v) in ink.iter().enumerate() {
        if v >= high {
            out.data[i] = 1;
            st.push(i);
        }
    }
    while let Some(i) = st.pop() {
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        for dy in -1..=1isize {
            for dx in -1..=1isize {
                let (xx, yy) = (x + dx, y + dy);
                if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                    continue;
                }
                let j = yy as usize * w + xx as usize;
                if out.data[j] == 0 && ink[j] >= low {
                    out.data[j] = 1;
                    st.push(j);
                }
            }
        }
    }
    out
}

/// Vectorise dark lines on a light background.
/// * `clip`: subject mask (any size, same aspect; > 127 = subject).
/// * `gate`: annotator ink map (any size; bright = line), used when `gate_radius >= 0`.
///
/// Output coordinates span `out_w` x `out_h`.
pub fn vectorize(gray: &GrayImage, clip: Option<&GrayImage>, gate: Option<&GrayImage>, p: &VectorizeParams, out_w: f32, out_h: f32) -> Vectorized {
    let (tw, th) = trace_dims(gray.width(), gray.height(), p.trace_long);
    let (w, h) = (tw as usize, th as usize);
    let up = if (tw, th) == gray.dimensions() { gray.clone() } else { image::imageops::resize(gray, tw, th, FilterType::Triangle) };
    let mut inkf: Vec<f32> = up.as_raw().iter().map(|&v| 1.0 - v as f32 / 255.0).collect();

    if let (Some(g), true) = (gate, p.gate_radius >= 0.0) {
        let g = if g.dimensions() == (tw, th) { g.clone() } else { image::imageops::resize(g, tw, th, FilterType::Triangle) };
        let gf: Vec<f32> = g.as_raw().iter().map(|&v| v as f32 / 255.0).collect();
        let gm = max_filter(&gf, w, h, p.gate_radius.round() as usize);
        for (v, gv) in inkf.iter_mut().zip(gm) {
            if gv < p.gate_threshold {
                *v = 0.0;
            }
        }
    }

    if p.ridge_sigma > 0.0 {
        inkf = ridge_nms(&inkf, w, h, p.ridge_sigma);
    }

    let mut ink = if p.threshold > 0 {
        let t = 1.0 - p.threshold as f32 / 255.0;
        Bin { w, h, data: inkf.iter().map(|&v| (v > t) as u8).collect() }
    } else if p.ink_high > 0.0 {
        hysteresis(&inkf, w, h, p.ink_high, p.ink_low.min(p.ink_high))
    } else {
        let t = otsu(gray).clamp(60, 220);
        Bin::from_gray(&up, |v| v <= t)
    };

    if let Some(c) = clip {
        let c = if c.dimensions() == (tw, th) { c.clone() } else { image::imageops::resize(c, tw, th, FilterType::Triangle) };
        let m = Bin::from_gray(&c, |v| v >= 128);
        let r = p.clip_margin.abs().round() as usize;
        let m = if p.clip_margin >= 0.0 { dilate(&m, r) } else { erode(&m, r) };
        for (v, k) in ink.data.iter_mut().zip(&m.data) {
            *v &= *k;
        }
    }

    ink.clear_border(1);
    remove_small(&mut ink, p.min_area.max(1));

    let mut skel = ink.clone();
    thin(&mut skel);

    let mut strokes = trace_graph(&skel, p.spur_len, p.join_through_junctions);
    link_gaps(&mut strokes, p.link_gap);
    if p.gap_close_frac > 0.0 {
        let diag = ((w * w + h * h) as f32).sqrt();
        close_gaps(&mut strokes, p.gap_close_frac * diag, p.gap_close_angle_deg, &skel);
    }
    strokes.retain(|st| {
        let l = poly_len(&st.pts);
        if st.closed || (st.start_free && st.end_free) { l >= p.min_len } else { l >= 2.0 }
    });
    if p.texture_sigma > 0.0 {
        let mut d = vec![0f32; w * h];
        for st in &strokes {
            for &(x, y) in &st.pts {
                let (xi, yi) = ((x.max(0.0) as usize).min(w - 1), (y.max(0.0) as usize).min(h - 1));
                d[yi * w + xi] = 1.0;
            }
        }
        let dens = crate::raster::gaussian_blur(&d, w, h, p.texture_sigma);
        strokes.retain(|st| {
            if poly_len(&st.pts) >= p.texture_len {
                return true;
            }
            let sum: f32 = st
                .pts
                .iter()
                .map(|&(x, y)| dens[((y.max(0.0) as usize).min(h - 1)) * w + (x.max(0.0) as usize).min(w - 1)])
                .sum();
            sum / (st.pts.len() as f32) < p.texture_density
        });
    }

    let fit = fit_params(p);
    let (fx, fy) = (out_w / tw as f32, out_h / th as f32);
    let paths: Vec<Path> = strokes
        .iter()
        .filter_map(|st| fit_polyline(&st.pts, st.closed, &fit))
        .map(|path| path.map(|(x, y)| (x * fx, y * fy)))
        .collect();
    let paths = order_paths(paths);
    Vectorized { paths, ink, skeleton: skel, trace_w: tw, trace_h: th }
}

fn fit_params(p: &VectorizeParams) -> FitParams {
    FitParams { error: p.fit_error.max(0.2), smooth_sigma: p.smooth_sigma, corner_window: p.corner_window.max(2), corner_deg: p.corner_deg }
}

/// Order paths so that consecutive paths continue each other where possible
/// (each starts where the previous ended; paths may be reversed), otherwise
/// jump to the top-most, left-most remaining start.
pub fn order_paths(mut paths: Vec<Path>) -> Vec<Path> {
    paths.sort_by(|a, b| (a.start.1, a.start.0).partial_cmp(&(b.start.1, b.start.0)).unwrap_or(std::cmp::Ordering::Equal));
    let key = |p: Pt| ((p.0 * 10.0).round() as i64, (p.1 * 10.0).round() as i64);
    let end_of = |p: &Path| p.segs.last().map(|s| s.end()).unwrap_or(p.start);
    let mut by_point: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in paths.iter().enumerate() {
        by_point.entry(key(p.start)).or_default().push(i);
        by_point.entry(key(end_of(p))).or_default().push(i);
    }
    let mut used = vec![false; paths.len()];
    let mut out = Vec::with_capacity(paths.len());
    for first in 0..paths.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut cur = paths[first].clone();
        loop {
            let end = end_of(&cur);
            out.push(cur);
            let next = by_point.get(&key(end)).and_then(|v| v.iter().copied().find(|&j| !used[j]));
            let Some(j) = next else { break };
            used[j] = true;
            cur = if key(paths[j].start) == key(end) { paths[j].clone() } else { reverse_path(&paths[j]) };
        }
    }
    out
}

/// Same geometry, traversed the other way.
pub fn reverse_path(p: &Path) -> Path {
    use crate::curves::Seg;
    let mut pts = vec![p.start];
    pts.extend(p.segs.iter().map(|s| s.end()));
    let mut segs = Vec::with_capacity(p.segs.len());
    for i in (0..p.segs.len()).rev() {
        let to = pts[i];
        segs.push(match p.segs[i] {
            Seg::Line(_) => Seg::Line(to),
            Seg::Cubic(a, b, _) => Seg::Cubic(b, a, to),
        });
    }
    Path { start: *pts.last().unwrap(), segs, closed: p.closed }
}

/// Strokes along the subject silhouette where the drawing has no ink nearby.
/// `loops` are closed contours in trace coordinates (`Vectorized::trace_w` x `trace_h`).
pub fn silhouette_strokes(loops: &[Vec<Pt>], v: &Vectorized, p: &VectorizeParams, out_w: f32, out_h: f32) -> Vec<Path> {
    let near = dilate(&v.ink, 6);
    let covered = |q: Pt| near.get(q.0 as isize, q.1 as isize) != 0;
    let min_len = p.min_len;
    let fit = fit_params(p);
    let (fx, fy) = (out_w / v.trace_w as f32, out_h / v.trace_h as f32);
    let mut out = Vec::new();
    for lp in loops {
        if lp.len() < 3 {
            continue;
        }
        let flags: Vec<bool> = lp.iter().map(|&q| covered(q)).collect();
        let mut runs: Vec<(Vec<Pt>, bool)> = Vec::new();
        if flags.iter().all(|&c| !c) {
            runs.push((lp.clone(), true));
        } else if flags.iter().any(|&c| !c) {
            // start on a covered point, then collect the uncovered runs
            let st = flags.iter().position(|&c| c).unwrap();
            let n = lp.len();
            let mut cur: Vec<Pt> = Vec::new();
            for k in 0..=n {
                let i = (st + k) % n;
                if k < n && !flags[i] {
                    if cur.is_empty() {
                        cur.push(lp[(i + n - 1) % n]);
                    }
                    cur.push(lp[i]);
                } else if !cur.is_empty() {
                    cur.push(lp[i]);
                    runs.push((std::mem::take(&mut cur), false));
                }
            }
        }
        for (run, closed) in runs {
            if poly_len(&run) < min_len {
                continue;
            }
            if let Some(path) = fit_polyline(&run, closed, &fit) {
                out.push(path.map(|(x, y)| (x * fx, y * fy)));
            }
        }
    }
    out
}

// ------------------------------------------------------------------ thinning

const NB8: [(isize, isize); 8] = [(0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1)];

/// Zhang-Suen thinning followed by staircase-corner removal (leaves an 8-connected,
/// 1-px skeleton where regular line pixels have exactly two neighbours).
pub fn thin(img: &mut Bin) {
    let w = img.w;
    img.clear_border(1);
    let mut cand: Vec<usize> = (0..img.data.len()).filter(|&i| img.data[i] != 0).collect();
    let mut del = Vec::new();
    loop {
        let mut changed = false;
        for pass in 0..2 {
            del.clear();
            for &i in &cand {
                if img.data[i] == 0 {
                    continue;
                }
                let d = &img.data;
                let p2 = d[i - w];
                let p3 = d[i - w + 1];
                let p4 = d[i + 1];
                let p5 = d[i + w + 1];
                let p6 = d[i + w];
                let p7 = d[i + w - 1];
                let p8 = d[i - 1];
                let p9 = d[i - w - 1];
                let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                if !(2..=6).contains(&b) {
                    continue;
                }
                let seq = [p2, p3, p4, p5, p6, p7, p8, p9, p2];
                let a = seq.windows(2).filter(|s| s[0] == 0 && s[1] == 1).count();
                if a != 1 {
                    continue;
                }
                if pass == 0 {
                    if p2 * p4 * p6 != 0 || p4 * p6 * p8 != 0 {
                        continue;
                    }
                } else if p2 * p4 * p8 != 0 || p2 * p6 * p8 != 0 {
                    continue;
                }
                del.push(i);
            }
            for &i in &del {
                img.data[i] = 0;
            }
            changed |= !del.is_empty();
        }
        cand.retain(|&i| img.data[i] != 0);
        if !changed {
            break;
        }
    }
    // Staircase corners: a pixel whose 4-neighbours form an L is redundant.
    for &i in &cand {
        let d = &img.data;
        if d[i] == 0 {
            continue;
        }
        let (n, s, e, wt) = (d[i - w], d[i + w], d[i + 1], d[i - 1]);
        let redundant = (n == 1 && e == 1 && d[i + w - 1] == 0 && s == 0 && wt == 0)
            || (n == 1 && wt == 1 && d[i + w + 1] == 0 && s == 0 && e == 0)
            || (s == 1 && e == 1 && d[i - w - 1] == 0 && n == 0 && wt == 0)
            || (s == 1 && wt == 1 && d[i - w + 1] == 0 && n == 0 && e == 0);
        if redundant {
            img.data[i] = 0;
        }
    }
}

// ------------------------------------------------------------------ graph tracing

const NONE: usize = usize::MAX;

#[derive(Clone, Debug)]
struct Edge {
    pts: Vec<Pt>,
    a: usize,
    b: usize,
    alive: bool,
}

#[derive(Clone, Debug)]
pub struct Stroke {
    pub pts: Vec<Pt>,
    pub closed: bool,
    /// The start/end is a free line end (not a junction).
    pub start_free: bool,
    pub end_free: bool,
}

struct Node {
    p: Pt,
    junction: bool,
}

/// Trace a 1-px skeleton into strokes. Spurs shorter than `spur` are pruned and
/// edges are chained through junctions along the straightest continuation.
pub fn trace_graph(sk: &Bin, spur: f32, join_through_junctions: bool) -> Vec<Stroke> {
    let (w, h) = (sk.w, sk.h);
    let n = w * h;
    let set = |i: usize| sk.data[i] != 0;
    let nbrs = |i: usize| {
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        NB8.iter().filter_map(move |&(dx, dy)| {
            let (xx, yy) = (x + dx, y + dy);
            if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                return None;
            }
            let j = yy as usize * w + xx as usize;
            if sk.data[j] != 0 { Some(j) } else { None }
        })
    };
    let mut deg = vec![0u8; n];
    for i in 0..n {
        if set(i) {
            deg[i] = nbrs(i).count() as u8;
        }
    }
    let center = |i: usize| ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);

    // Nodes: junction clusters (8-connected deg>=3 pixels) and endpoints.
    let mut node_of = vec![NONE; n];
    let mut nodes: Vec<Node> = Vec::new();
    let (jl, _) = crate::raster::label_components(w, h, true, |i| set(i) && deg[i] >= 3);
    let mut cluster_node: HashMap<u32, usize> = HashMap::new();
    let mut acc: Vec<(f32, f32, f32)> = Vec::new();
    for i in 0..n {
        if !set(i) {
            continue;
        }
        if deg[i] >= 3 {
            let id = *cluster_node.entry(jl[i]).or_insert_with(|| {
                nodes.push(Node { p: (0.0, 0.0), junction: true });
                acc.push((0.0, 0.0, 0.0));
                nodes.len() - 1
            });
            let c = center(i);
            acc[id].0 += c.0;
            acc[id].1 += c.1;
            acc[id].2 += 1.0;
            node_of[i] = id;
        } else if deg[i] == 1 {
            nodes.push(Node { p: center(i), junction: false });
            acc.push((0.0, 0.0, 0.0));
            node_of[i] = nodes.len() - 1;
        }
    }
    for (nd, a) in nodes.iter_mut().zip(&acc) {
        if nd.junction && a.2 > 0.0 {
            nd.p = (a.0 / a.2, a.1 / a.2);
        }
    }
    let is_node = |i: usize| node_of[i] != NONE;
    let node_pt = |i: usize| nodes[node_of[i]].p;

    let mut edges: Vec<Edge> = Vec::new();
    let mut visited = vec![false; n];
    let mut direct: HashSet<(usize, usize)> = HashSet::new();
    let mut extra_nodes: Vec<Node> = Vec::new();
    for i in 0..n {
        if !is_node(i) {
            continue;
        }
        for j in nbrs(i).collect::<Vec<_>>() {
            if is_node(j) {
                if node_of[j] == node_of[i] {
                    continue;
                }
                let nk = (node_of[i].min(node_of[j]), node_of[i].max(node_of[j]));
                if direct.insert(nk) {
                    edges.push(Edge { pts: vec![node_pt(i), node_pt(j)], a: node_of[i], b: node_of[j], alive: true });
                }
                continue;
            }
            if visited[j] {
                continue;
            }
            // Walk along degree-2 pixels until the next node.
            let mut pts = vec![node_pt(i), center(j)];
            visited[j] = true;
            let (mut prev, mut cur) = (i, j);
            let mut end = NONE;
            loop {
                let next = nbrs(cur).find(|&k| k != prev && (is_node(k) || !visited[k]));
                let Some(k) = next else { break };
                if is_node(k) {
                    pts.push(node_pt(k));
                    end = node_of[k];
                    break;
                }
                visited[k] = true;
                pts.push(center(k));
                prev = cur;
                cur = k;
            }
            if end == NONE {
                // Dead end without a node (shouldn't happen); treat the last pixel as free.
                extra_nodes.push(Node { p: *pts.last().unwrap(), junction: false });
                end = nodes.len() + extra_nodes.len() - 1;
            }
            if end == node_of[i] && poly_len(&pts) < 4.0 {
                continue; // tiny loop around a junction cluster
            }
            edges.push(Edge { pts, a: node_of[i], b: end, alive: true });
        }
    }
    nodes.extend(extra_nodes);
    // Pure loops (all pixels have two neighbours).
    let mut loops: Vec<Stroke> = Vec::new();
    for s in 0..n {
        if !set(s) || is_node(s) || visited[s] || deg[s] != 2 {
            continue;
        }
        visited[s] = true;
        let mut pts = vec![center(s)];
        let (mut prev, mut cur) = (NONE, s);
        while let Some(k) = nbrs(cur).find(|&k| k != prev && !visited[k]) {
            visited[k] = true;
            pts.push(center(k));
            prev = cur;
            cur = k;
        }
        if pts.len() >= 3 {
            loops.push(Stroke { pts, closed: true, start_free: false, end_free: false });
        }
    }

    // Degrees.
    let mut ndeg = vec![0usize; nodes.len()];
    for e in &edges {
        ndeg[e.a] += 1;
        ndeg[e.b] += 1;
    }
    // Spur pruning (shortest first, keep junction degree >= 2 after removal).
    for _ in 0..3 {
        let mut cands: Vec<(f32, usize)> = edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.alive)
            .filter(|(_, e)| (ndeg[e.a] == 1 && ndeg[e.b] >= 3) || (ndeg[e.b] == 1 && ndeg[e.a] >= 3))
            .map(|(k, e)| (poly_len(&e.pts), k))
            .filter(|(l, _)| *l < spur)
            .collect();
        if cands.is_empty() {
            break;
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut any = false;
        for (_, k) in cands {
            let (a, b) = (edges[k].a, edges[k].b);
            let junction = if ndeg[a] == 1 { b } else { a };
            if ndeg[junction] >= 3 {
                edges[k].alive = false;
                ndeg[a] -= 1;
                ndeg[b] -= 1;
                any = true;
            }
        }
        if !any {
            break;
        }
    }

    // Pair edge ends at each node: degree-2 nodes always continue; at junctions
    // pair the straightest continuations (angle between > ~140°).
    type End = (usize, bool); // (edge, at_b_end)
    let mut at_node: Vec<Vec<End>> = vec![Vec::new(); nodes.len()];
    for (k, e) in edges.iter().enumerate() {
        if e.alive {
            at_node[e.a].push((k, false));
            at_node[e.b].push((k, true));
        }
    }
    let out_dir = |end: End| -> Pt {
        let pts = &edges[end.0].pts;
        let walk: Vec<Pt> = if end.1 { pts.iter().rev().copied().collect() } else { pts.clone() };
        let target = (spur * 0.8).max(4.0);
        let mut d = 0.0;
        let mut q = walk[walk.len() - 1];
        for wnd in walk.windows(2) {
            d += ((wnd[1].0 - wnd[0].0).powi(2) + (wnd[1].1 - wnd[0].1).powi(2)).sqrt();
            if d >= target {
                q = wnd[1];
                break;
            }
        }
        let v = (q.0 - walk[0].0, q.1 - walk[0].1);
        let l = (v.0 * v.0 + v.1 * v.1).sqrt().max(1e-6);
        (v.0 / l, v.1 / l)
    };
    let mut pair: HashMap<End, End> = HashMap::new();
    for ends in &at_node {
        if ends.len() == 2 {
            pair.insert(ends[0], ends[1]);
            pair.insert(ends[1], ends[0]);
        } else if ends.len() >= 3 && join_through_junctions {
            let dirs: Vec<Pt> = ends.iter().map(|&e| out_dir(e)).collect();
            let mut cands = Vec::new();
            for i in 0..ends.len() {
                for j in i + 1..ends.len() {
                    let score = -(dirs[i].0 * dirs[j].0 + dirs[i].1 * dirs[j].1);
                    if score > 0.77 {
                        cands.push((score, i, j));
                    }
                }
            }
            cands.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut used = vec![false; ends.len()];
            for (_, i, j) in cands {
                if !used[i] && !used[j] {
                    used[i] = true;
                    used[j] = true;
                    pair.insert(ends[i], ends[j]);
                    pair.insert(ends[j], ends[i]);
                }
            }
        }
    }

    let mut used = vec![false; edges.len()];
    let mut strokes = Vec::new();
    // Append edge `k` entered at end `from_b` (true = entering at b, so walk b->a).
    let append = |pts: &mut Vec<Pt>, k: usize, from_b: bool, edges: &Vec<Edge>| {
        let e = &edges[k].pts;
        let seq: Box<dyn Iterator<Item = &Pt>> = if from_b { Box::new(e.iter().rev()) } else { Box::new(e.iter()) };
        for (idx, &q) in seq.enumerate() {
            if idx == 0 && !pts.is_empty() {
                continue;
            }
            pts.push(q);
        }
    };
    let chain = |start: End, used: &mut Vec<bool>| -> Stroke {
        let mut pts = Vec::new();
        let mut cur = start;
        let start_node = if start.1 { edges[start.0].b } else { edges[start.0].a };
        let mut closed = false;
        let end_node;
        loop {
            used[cur.0] = true;
            append(&mut pts, cur.0, cur.1, &edges);
            let exit: End = (cur.0, !cur.1);
            let exit_node = if exit.1 { edges[cur.0].b } else { edges[cur.0].a };
            match pair.get(&exit) {
                Some(&nx) if nx == start => {
                    closed = true;
                    end_node = exit_node;
                    break;
                }
                Some(&nx) if !used[nx.0] => cur = nx,
                _ => {
                    end_node = exit_node;
                    break;
                }
            }
        }
        if closed && pts.len() > 1 && pts[0] == pts[pts.len() - 1] {
            pts.pop();
        }
        Stroke {
            pts,
            closed,
            start_free: !closed && !nodes[start_node].junction,
            end_free: !closed && !nodes[end_node].junction,
        }
    };
    for k in 0..edges.len() {
        if !edges[k].alive || used[k] {
            continue;
        }
        for end in [(k, false), (k, true)] {
            if !used[k] && !pair.contains_key(&end) {
                strokes.push(chain(end, &mut used));
            }
        }
    }
    // Remaining edges form cycles through junction pairings.
    for k in 0..edges.len() {
        if edges[k].alive && !used[k] {
            strokes.push(chain((k, false), &mut used));
        }
    }
    strokes.extend(loops);
    strokes.retain(|s| s.pts.len() >= 2);
    strokes
}

// ------------------------------------------------------------------ gap linking

/// Join free line ends that nearly touch and point at each other; close strokes
/// whose own two ends nearly meet.
pub fn link_gaps(strokes: &mut Vec<Stroke>, max_gap: f32) {
    if max_gap <= 0.0 {
        return;
    }
    for st in strokes.iter_mut() {
        if !st.closed && st.start_free && st.end_free && st.pts.len() > 3 {
            let (a, b) = (st.pts[0], st.pts[st.pts.len() - 1]);
            let d = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
            if d <= max_gap && poly_len(&st.pts) > 6.0 * max_gap {
                st.closed = true;
                st.start_free = false;
                st.end_free = false;
            }
        }
    }
    join_free_ends(strokes, max_gap, 0.6, 0.5, 6, None);
}

/// Gap closing for dashed strokes: join free ends up to `max_gap` apart whose end tangents are
/// collinear within `max_angle_deg` (with each other and with the bridge), when the straight
/// bridge doesn't cross other strokes (`ink`: the skeleton; 2 px at each end are ignored).
pub fn close_gaps(strokes: &mut Vec<Stroke>, max_gap: f32, max_angle_deg: f32, ink: &Bin) {
    if max_gap <= 0.0 {
        return;
    }
    let c = max_angle_deg.to_radians().cos();
    join_free_ends(strokes, max_gap, c, c, 10, Some(ink));
}

fn bridge_is_clear(a: Pt, b: Pt, ink: &Bin) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    let n = len.ceil() as usize;
    for k in 0..=n {
        let t = k as f32 / n.max(1) as f32;
        let along = t * len;
        if along < 2.0 || len - along < 2.0 {
            continue;
        }
        let (x, y) = (a.0 + dx * t, a.1 + dy * t);
        if ink.get(x.floor() as isize, y.floor() as isize) != 0 {
            return false;
        }
    }
    true
}

fn join_free_ends(strokes: &mut Vec<Stroke>, max_gap: f32, min_opp: f32, min_toward: f32, dir_k: usize, blocker: Option<&Bin>) {
    let dir_at = |p: &[Pt], at_end: bool| -> Pt {
        let k = (p.len() - 1).min(dir_k);
        let (a, b) = if at_end { (p[p.len() - 1], p[p.len() - 1 - k]) } else { (p[0], p[k]) };
        let (dx, dy) = (a.0 - b.0, a.1 - b.1);
        let m = (dx * dx + dy * dy).sqrt().max(1e-6);
        (dx / m, dy / m)
    };
    for _ in 0..6 {
        struct FreeEnd {
            si: usize,
            at_end: bool,
            p: Pt,
            d: Pt,
        }
        let mut ends = Vec::new();
        for (si, st) in strokes.iter().enumerate() {
            if st.closed || st.pts.len() < 2 {
                continue;
            }
            if st.start_free {
                ends.push(FreeEnd { si, at_end: false, p: st.pts[0], d: dir_at(&st.pts, false) });
            }
            if st.end_free {
                ends.push(FreeEnd { si, at_end: true, p: st.pts[st.pts.len() - 1], d: dir_at(&st.pts, true) });
            }
        }
        let cell = max_gap.max(1.0);
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (ei, e) in ends.iter().enumerate() {
            grid.entry(((e.p.0 / cell).floor() as i32, (e.p.1 / cell).floor() as i32)).or_default().push(ei);
        }
        let mut cands = Vec::new();
        for (ei, e) in ends.iter().enumerate() {
            let (cx, cy) = ((e.p.0 / cell).floor() as i32, (e.p.1 / cell).floor() as i32);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(list) = grid.get(&(cx + dx, cy + dy)) else { continue };
                    for &fj in list {
                        if fj <= ei {
                            continue;
                        }
                        let f = &ends[fj];
                        if f.si == e.si {
                            continue;
                        }
                        let (vx, vy) = (f.p.0 - e.p.0, f.p.1 - e.p.1);
                        let dist = (vx * vx + vy * vy).sqrt();
                        if dist > max_gap {
                            continue;
                        }
                        let opp = -(e.d.0 * f.d.0 + e.d.1 * f.d.1);
                        if opp < min_opp {
                            continue;
                        }
                        if dist > 1.5 {
                            let t1 = (e.d.0 * vx + e.d.1 * vy) / dist;
                            let t2 = -(f.d.0 * vx + f.d.1 * vy) / dist;
                            if t1 < min_toward || t2 < min_toward {
                                continue;
                            }
                        }
                        if let Some(ink) = blocker {
                            if !bridge_is_clear(e.p, f.p, ink) {
                                continue;
                            }
                        }
                        cands.push((dist * (2.0 - opp), ei, fj));
                    }
                }
            }
        }
        if cands.is_empty() {
            break;
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut used = vec![false; strokes.len()];
        let mut merged = Vec::new();
        for (_, ei, fj) in cands {
            let (e, f) = (&ends[ei], &ends[fj]);
            if used[e.si] || used[f.si] {
                continue;
            }
            used[e.si] = true;
            used[f.si] = true;
            let a = &strokes[e.si];
            let b = &strokes[f.si];
            // a oriented so that the linked end is last; b so that it is first.
            let mut pts: Vec<Pt> = if e.at_end { a.pts.clone() } else { a.pts.iter().rev().copied().collect() };
            let bp: Vec<Pt> = if f.at_end { b.pts.iter().rev().copied().collect() } else { b.pts.clone() };
            let start_free = if e.at_end { a.start_free } else { a.end_free };
            let end_free = if f.at_end { b.start_free } else { b.end_free };
            pts.extend(bp);
            merged.push(Stroke { pts, closed: false, start_free, end_free });
        }
        let mut k = 0;
        strokes.retain(|_| {
            let keep = !used[k];
            k += 1;
            keep
        });
        strokes.extend(merged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curves::Seg;
    use image::Luma;

    fn canvas(w: u32, h: u32) -> GrayImage {
        GrayImage::from_pixel(w, h, Luma([255]))
    }

    fn disc(img: &mut GrayImage, cx: f32, cy: f32, r: f32) {
        for y in 0..img.height() {
            for x in 0..img.width() {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                if d <= r {
                    img.put_pixel(x, y, Luma([0]));
                }
            }
        }
    }

    fn thick_line(img: &mut GrayImage, a: Pt, b: Pt, r: f32) {
        let steps = 400;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            disc_fast(img, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, r);
        }
    }

    fn disc_fast(img: &mut GrayImage, cx: f32, cy: f32, r: f32) {
        let (x0, x1) = ((cx - r - 1.0).max(0.0) as u32, ((cx + r + 1.0) as u32).min(img.width() - 1));
        let (y0, y1) = ((cy - r - 1.0).max(0.0) as u32, ((cy + r + 1.0) as u32).min(img.height() - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                if ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt() <= r {
                    img.put_pixel(x, y, Luma([0]));
                }
            }
        }
    }

    fn params() -> VectorizeParams {
        VectorizeParams { trace_long: 400, ..VectorizeParams::default() }
    }

    #[test]
    fn ring_becomes_one_closed_curve() {
        let mut img = canvas(200, 200);
        disc(&mut img, 100.0, 100.0, 62.0);
        let mut inner = canvas(200, 200);
        disc(&mut inner, 100.0, 100.0, 59.0);
        for (p, q) in img.pixels_mut().zip(inner.pixels()) {
            if q.0[0] == 0 {
                p.0[0] = 255;
            }
        }
        let v = vectorize(&img, None, None, &params(), 200.0, 200.0);
        assert_eq!(v.paths.len(), 1, "{:?}", v.paths);
        let p = &v.paths[0];
        assert!(p.closed);
        assert!(p.segs.iter().any(|s| matches!(s, Seg::Cubic(..))));
        assert!(p.segs.len() <= 12, "{} segs", p.segs.len());
        // radius preserved
        for s in &p.segs {
            let e = s.end();
            let r = ((e.0 - 100.0).powi(2) + (e.1 - 100.0).powi(2)).sqrt();
            assert!((r - 60.5).abs() < 2.5, "r = {r}");
        }
    }

    #[test]
    fn line_becomes_one_path() {
        let mut img = canvas(240, 160);
        thick_line(&mut img, (20.0, 30.0), (210.0, 130.0), 2.0);
        let v = vectorize(&img, None, None, &params(), 240.0, 160.0);
        assert_eq!(v.paths.len(), 1, "{:?}", v.paths);
        let p = &v.paths[0];
        assert!(!p.closed);
        assert_eq!(p.segs.len(), 1);
        assert!(matches!(p.segs[0], Seg::Line(_)));
        let e = p.segs[0].end();
        let (a, b) = if p.start.0 < e.0 { (p.start, e) } else { (e, p.start) };
        assert!((a.0 - 20.0).abs() < 4.0 && (a.1 - 30.0).abs() < 4.0, "{a:?}");
        assert!((b.0 - 210.0).abs() < 4.0 && (b.1 - 130.0).abs() < 4.0, "{b:?}");
    }

    #[test]
    fn cross_splits_at_junction_or_continues_straight() {
        let mut img = canvas(200, 200);
        thick_line(&mut img, (20.0, 100.0), (180.0, 100.0), 2.0);
        thick_line(&mut img, (100.0, 20.0), (100.0, 180.0), 2.0);
        let v = vectorize(&img, None, None, &params(), 200.0, 200.0);
        assert_eq!(v.paths.len(), 4, "junction-to-junction runs: {:?}", v.paths);
        // consecutive paths chain end-to-start
        let end0 = v.paths[0].segs.last().unwrap().end();
        assert!(((v.paths[1].start.0 - end0.0).abs() + (v.paths[1].start.1 - end0.1).abs()) < 0.01);
        let v = vectorize(&img, None, None, &VectorizeParams { join_through_junctions: true, ..params() }, 200.0, 200.0);
        assert_eq!(v.paths.len(), 2, "{:?}", v.paths);
        assert!(v.paths.iter().all(|p| p.segs.iter().all(|s| matches!(s, Seg::Line(_)))));
    }

    #[test]
    fn specks_and_short_strokes_are_dropped_and_scaling_applies() {
        let mut img = canvas(200, 100);
        thick_line(&mut img, (20.0, 50.0), (180.0, 50.0), 1.5);
        disc(&mut img, 50.0, 80.0, 1.0); // speck
        thick_line(&mut img, (100.0, 10.0), (104.0, 10.0), 1.0); // short stroke
        let v = vectorize(&img, None, None, &params(), 2400.0, 1200.0);
        assert_eq!(v.paths.len(), 1);
        let p = &v.paths[0];
        assert!((p.start.1 - 600.0).abs() < 20.0);
    }

    #[test]
    fn gap_closing_joins_collinear_dashes_only() {
        let mut img = canvas(400, 200);
        // a dashed horizontal line: 5 dashes of 30 px with 12 px gaps
        for k in 0..5 {
            let x0 = 20.0 + k as f32 * 42.0;
            thick_line(&mut img, (x0, 60.0), (x0 + 30.0, 60.0), 1.5);
        }
        // two dashes at a right angle: must not be joined
        thick_line(&mut img, (40.0, 140.0), (100.0, 140.0), 1.5);
        thick_line(&mut img, (112.0, 150.0), (112.0, 190.0), 1.5);
        let p = VectorizeParams { trace_long: 400, min_len: 20.0, ..params() };
        let v = vectorize(&img, None, None, &p, 400.0, 200.0);
        assert!(v.paths.len() >= 7, "without gap closing the dashes stay separate: {}", v.paths.len());
        let v = vectorize(&img, None, None, &VectorizeParams { gap_close_frac: 0.035, ..p }, 400.0, 200.0);
        let upper = v.paths.iter().filter(|q| q.start.1 < 100.0).count();
        assert_eq!(upper, 1, "dashes joined into one stroke");
        let lower = v.paths.iter().filter(|q| q.start.1 > 100.0).count();
        assert_eq!(lower, 2, "perpendicular strokes stay apart");
    }

    #[test]
    fn clip_mask_removes_outside_ink() {
        let mut img = canvas(200, 100);
        thick_line(&mut img, (10.0, 50.0), (190.0, 50.0), 1.5);
        let mut clip = GrayImage::new(200, 100);
        for y in 0..100 {
            for x in 0..100 {
                clip.put_pixel(x, y, Luma([255]));
            }
        }
        let v = vectorize(&img, Some(&clip), None, &params(), 200.0, 100.0);
        assert_eq!(v.paths.len(), 1);
        let p = &v.paths[0];
        let xs = [p.start.0, p.segs.last().unwrap().end().0];
        assert!(xs.iter().all(|&x| x < 104.0), "clip (dilated by 3 trace px): {xs:?}");
    }
}
