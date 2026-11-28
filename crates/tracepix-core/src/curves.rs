//! Polyline -> smooth path: Gaussian point smoothing, corner detection and
//! Philip J. Schneider's least-squares cubic Bézier fitting ("An Algorithm for
//! Automatically Fitting Digitized Curves", Graphics Gems 1990).

use crate::raster::{Pt, rdp};

/// One drawing command after the start point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(Pt),
    Cubic(Pt, Pt, Pt),
}

impl Seg {
    pub fn end(&self) -> Pt {
        match *self {
            Seg::Line(p) | Seg::Cubic(_, _, p) => p,
        }
    }
}

/// A vector stroke: a start point plus line/cubic segments.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub start: Pt,
    pub segs: Vec<Seg>,
    pub closed: bool,
}

impl Path {
    pub fn map(&self, f: impl Fn(Pt) -> Pt) -> Path {
        Path {
            start: f(self.start),
            segs: self
                .segs
                .iter()
                .map(|s| match *s {
                    Seg::Line(p) => Seg::Line(f(p)),
                    Seg::Cubic(a, b, c) => Seg::Cubic(f(a), f(b), f(c)),
                })
                .collect(),
            closed: self.closed,
        }
    }

    pub fn polygon(pts: &[Pt], closed: bool) -> Path {
        Path { start: pts[0], segs: pts[1..].iter().map(|&p| Seg::Line(p)).collect(), closed }
    }
}

#[inline]
fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}
#[inline]
fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}
#[inline]
fn mul(a: Pt, s: f32) -> Pt {
    (a.0 * s, a.1 * s)
}
#[inline]
fn dot(a: Pt, b: Pt) -> f32 {
    a.0 * b.0 + a.1 * b.1
}
#[inline]
fn len(a: Pt) -> f32 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}
#[inline]
fn norm(a: Pt) -> Pt {
    let l = len(a).max(1e-12);
    (a.0 / l, a.1 / l)
}

pub fn smooth_points(pts: &[Pt], sigma: f32, closed: bool) -> Vec<Pt> {
    let n = pts.len();
    if n < 3 || sigma <= 0.0 {
        return pts.to_vec();
    }
    let rad = (sigma * 2.5).ceil() as usize;
    let k: Vec<f32> = (0..=2 * rad)
        .map(|i| {
            let d = i as f32 - rad as f32;
            (-(d * d) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    (0..n)
        .map(|i| {
            if !closed && (i == 0 || i == n - 1) {
                return pts[i];
            }
            // shrink the window near open ends so endpoints don't get dragged
            let r = if closed { rad } else { rad.min(i).min(n - 1 - i) };
            let (mut sx, mut sy, mut sw) = (0.0, 0.0, 0.0);
            for j in -(r as isize)..=(r as isize) {
                let idx = if closed { (i as isize + j).rem_euclid(n as isize) as usize } else { (i as isize + j) as usize };
                let w = k[(j + rad as isize) as usize];
                sx += pts[idx].0 * w;
                sy += pts[idx].1 * w;
                sw += w;
            }
            (sx / sw, sy / sw)
        })
        .collect()
}

/// Indices of sharp corners (turning angle over a window > threshold, local maxima).
fn find_corners(pts: &[Pt], closed: bool, win: usize, threshold_deg: f32) -> Vec<usize> {
    let n = pts.len();
    let thr = threshold_deg.to_radians();
    let mut ang = vec![0f32; n];
    for i in 0..n {
        let (a, b) = if closed {
            ((i + n - win % n) % n, (i + win) % n)
        } else {
            if i < win || i + win >= n {
                continue;
            }
            (i - win, i + win)
        };
        let v1 = sub(pts[i], pts[a]);
        let v2 = sub(pts[b], pts[i]);
        if len(v1) < 1e-6 || len(v2) < 1e-6 {
            continue;
        }
        ang[i] = dot(norm(v1), norm(v2)).clamp(-1.0, 1.0).acos();
    }
    let mut corners = Vec::new();
    for i in 0..n {
        if ang[i] < thr {
            continue;
        }
        let mut is_max = true;
        for j in -(win as isize)..=(win as isize) {
            if j == 0 {
                continue;
            }
            let k = i as isize + j;
            let k = if closed {
                k.rem_euclid(n as isize) as usize
            } else if k < 0 || k >= n as isize {
                continue;
            } else {
                k as usize
            };
            if ang[k] > ang[i] || (ang[k] == ang[i] && k < i) {
                is_max = false;
                break;
            }
        }
        if is_max {
            corners.push(i);
        }
    }
    corners
}

type Bez = [Pt; 4];

fn bez_pt(b: &Bez, t: f32) -> Pt {
    let mt = 1.0 - t;
    let (c0, c1, c2, c3) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
    (
        c0 * b[0].0 + c1 * b[1].0 + c2 * b[2].0 + c3 * b[3].0,
        c0 * b[0].1 + c1 * b[1].1 + c2 * b[2].1 + c3 * b[3].1,
    )
}
fn bez_d1(b: &Bez, t: f32) -> Pt {
    let mt = 1.0 - t;
    add(add(mul(sub(b[1], b[0]), 3.0 * mt * mt), mul(sub(b[2], b[1]), 6.0 * mt * t)), mul(sub(b[3], b[2]), 3.0 * t * t))
}
fn bez_d2(b: &Bez, t: f32) -> Pt {
    let mt = 1.0 - t;
    add(
        mul(add(sub(b[2], mul(b[1], 2.0)), b[0]), 6.0 * mt),
        mul(add(sub(b[3], mul(b[2], 2.0)), b[1]), 6.0 * t),
    )
}

fn chord_params(pts: &[Pt]) -> Vec<f32> {
    let mut u = Vec::with_capacity(pts.len());
    u.push(0.0);
    for i in 1..pts.len() {
        let l = u[i - 1] + len(sub(pts[i], pts[i - 1]));
        u.push(l);
    }
    let tot = u.last().copied().filter(|&t| t > 0.0).unwrap_or(1.0);
    u.iter().map(|v| v / tot).collect()
}

fn generate_bezier(pts: &[Pt], u: &[f32], t1: Pt, t2: Pt) -> Bez {
    let p0 = pts[0];
    let p3 = pts[pts.len() - 1];
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, &t) in u.iter().enumerate() {
        let mt = 1.0 - t;
        let (b0, b1, b2, b3) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
        let a1 = mul(t1, b1);
        let a2 = mul(t2, b2);
        c00 += dot(a1, a1);
        c01 += dot(a1, a2);
        c11 += dot(a2, a2);
        let tmp = sub(pts[i], add(mul(p0, b0 + b1), mul(p3, b2 + b3)));
        x0 += dot(a1, tmp);
        x1 += dot(a2, tmp);
    }
    let det = c00 * c11 - c01 * c01;
    let (mut al1, mut al2) = (0.0, 0.0);
    if det.abs() > 1e-12 {
        al1 = (x0 * c11 - c01 * x1) / det;
        al2 = (c00 * x1 - x0 * c01) / det;
    }
    let seg_len = len(sub(p3, p0));
    let eps = 1e-6 * seg_len;
    if al1 < eps || al2 < eps || al1 > seg_len * 2.0 || al2 > seg_len * 2.0 {
        al1 = seg_len / 3.0;
        al2 = al1;
    }
    [p0, add(p0, mul(t1, al1)), add(p3, mul(t2, al2)), p3]
}

fn max_error(pts: &[Pt], bez: &Bez, u: &[f32]) -> (f32, usize) {
    let mut max_d = 0.0;
    let mut split = pts.len() / 2;
    for i in 1..pts.len() - 1 {
        let p = bez_pt(bez, u[i]);
        let d = (p.0 - pts[i].0).powi(2) + (p.1 - pts[i].1).powi(2);
        if d >= max_d {
            max_d = d;
            split = i;
        }
    }
    (max_d, split)
}

fn reparameterize(pts: &[Pt], u: &[f32], bez: &Bez) -> Vec<f32> {
    u.iter()
        .zip(pts)
        .map(|(&t, &p)| {
            let d = sub(bez_pt(bez, t), p);
            let d1 = bez_d1(bez, t);
            let d2 = bez_d2(bez, t);
            let num = dot(d, d1);
            let den = dot(d1, d1) + dot(d, d2);
            if den.abs() < 1e-12 { t } else { (t - num / den).clamp(0.0, 1.0) }
        })
        .collect()
}

fn fit_cubic(pts: &[Pt], t1: Pt, t2: Pt, err2: f32, out: &mut Vec<Bez>, depth: u32) {
    let n = pts.len();
    if n == 2 {
        let d = len(sub(pts[1], pts[0])) / 3.0;
        out.push([pts[0], add(pts[0], mul(t1, d)), add(pts[1], mul(t2, d)), pts[1]]);
        return;
    }
    let mut u = chord_params(pts);
    let mut bez = generate_bezier(pts, &u, t1, t2);
    let (mut e, mut split) = max_error(pts, &bez, &u);
    if e < err2 {
        out.push(bez);
        return;
    }
    if e < err2 * 4.0 {
        for _ in 0..20 {
            u = reparameterize(pts, &u, &bez);
            bez = generate_bezier(pts, &u, t1, t2);
            (e, split) = max_error(pts, &bez, &u);
            if e < err2 {
                out.push(bez);
                return;
            }
        }
    }
    if depth > 40 {
        out.push(bez);
        return;
    }
    let split = split.clamp(1, n - 2);
    let tc = norm(sub(pts[split - 1], pts[split + 1]));
    fit_cubic(&pts[..=split], t1, tc, err2, out, depth + 1);
    fit_cubic(&pts[split..], mul(tc, -1.0), t2, err2, out, depth + 1);
}

fn end_tangent(pts: &[Pt], at_start: bool) -> Pt {
    let n = pts.len();
    let k = 3.min(n - 1);
    if at_start { norm(sub(pts[k], pts[0])) } else { norm(sub(pts[n - 1 - k], pts[n - 1])) }
}

fn is_straight(pts: &[Pt], tol: f32) -> bool {
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let d = sub(b, a);
    let l = len(d);
    if l < 1e-6 {
        return false;
    }
    pts.iter().all(|p| ((p.0 - a.0) * d.1 - (p.1 - a.1) * d.0).abs() / l <= tol)
}

fn dedupe(pts: &[Pt], min_d: f32) -> Vec<Pt> {
    let mut out = vec![pts[0]];
    for &p in &pts[1..] {
        if len(sub(p, *out.last().unwrap())) > min_d {
            out.push(p);
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub struct FitParams {
    /// Max fitting error (px).
    pub error: f32,
    /// Gaussian smoothing of the traced points (px).
    pub smooth_sigma: f32,
    /// Half-window (in points) for corner detection.
    pub corner_window: usize,
    pub corner_deg: f32,
}

/// Fit a traced pixel polyline with lines and cubic Béziers.
pub fn fit_polyline(raw: &[Pt], closed: bool, p: &FitParams) -> Option<Path> {
    let mut pts: Vec<Pt> = raw.to_vec();
    if closed && pts.len() > 2 && pts[0] == pts[pts.len() - 1] {
        pts.pop();
    }
    if pts.len() < 2 {
        return None;
    }
    let pts = dedupe(&smooth_points(&pts, p.smooth_sigma, closed), 0.3);
    if pts.len() < 2 || (closed && pts.len() < 3) {
        return None;
    }
    let corners = if pts.len() > 2 * p.corner_window + 2 { find_corners(&pts, closed, p.corner_window, p.corner_deg) } else { vec![] };
    let pieces: Vec<Vec<Pt>> = if closed {
        if corners.is_empty() {
            let mut v = pts.clone();
            v.push(pts[0]);
            vec![v]
        } else {
            let c0 = corners[0];
            let n = pts.len();
            let mut rot: Vec<Pt> = pts[c0..].iter().chain(pts[..c0].iter()).copied().collect();
            rot.push(rot[0]);
            let mut cs: Vec<usize> = corners.iter().map(|&c| (c + n - c0) % n).collect();
            cs.push(n);
            cs.windows(2).map(|w| rot[w[0]..=w[1]].to_vec()).collect()
        }
    } else {
        let n = pts.len();
        let mut cs = vec![0];
        cs.extend(corners.into_iter().filter(|&c| c > 2 && c + 3 < n));
        cs.push(n - 1);
        cs.windows(2).map(|w| pts[w[0]..=w[1]].to_vec()).collect()
    };

    let err2 = p.error * p.error;
    let mut segs = Vec::new();
    for piece in &pieces {
        if piece.len() < 2 {
            continue;
        }
        let tol = (p.error * 0.5).min(0.8);
        if piece.len() <= 3 || is_straight(piece, tol) {
            segs.push(Seg::Line(piece[piece.len() - 1]));
            continue;
        }
        // Nearly-polygonal pieces (RDP finds just a few vertices) stay as straight runs.
        let simp = rdp(piece, tol);
        if simp.len() <= 3 && piece.len() > 8 && crate::raster::poly_len(&simp) > 0.0 && is_polyline_good(piece, &simp, tol) {
            for &q in &simp[1..] {
                segs.push(Seg::Line(q));
            }
            continue;
        }
        let mut bez = Vec::new();
        fit_cubic(piece, end_tangent(piece, true), end_tangent(piece, false), err2, &mut bez, 0);
        for b in bez {
            if is_straight(&b, 0.25) {
                segs.push(Seg::Line(b[3]));
            } else {
                segs.push(Seg::Cubic(b[1], b[2], b[3]));
            }
        }
    }
    if segs.is_empty() {
        return None;
    }
    let start = pieces[0][0];
    Some(Path { start, segs, closed })
}

/// True if the sharp polyline `simp` is within `tol` of every point of `piece`
/// (i.e. the piece really is a corner, not a curve).
fn is_polyline_good(piece: &[Pt], simp: &[Pt], tol: f32) -> bool {
    piece.iter().all(|&p| {
        simp.windows(2).any(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = sub(b, a);
            let l2 = dot(ab, ab).max(1e-12);
            let t = (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0);
            len(sub(p, add(a, mul(ab, t)))) <= tol
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_line_becomes_single_l() {
        let pts: Vec<Pt> = (0..50).map(|i| (i as f32, 10.0)).collect();
        let p = fit_polyline(&pts, false, &FitParams { error: 1.0, smooth_sigma: 1.5, corner_window: 5, corner_deg: 55.0 }).unwrap();
        assert_eq!(p.segs.len(), 1);
        assert!(matches!(p.segs[0], Seg::Line(_)));
    }

    #[test]
    fn circle_fits_few_cubics() {
        let pts: Vec<Pt> = (0..200)
            .map(|i| {
                let a = i as f32 / 200.0 * std::f32::consts::TAU;
                (50.0 + 30.0 * a.cos(), 50.0 + 30.0 * a.sin())
            })
            .collect();
        let p = fit_polyline(&pts, true, &FitParams { error: 0.8, smooth_sigma: 1.0, corner_window: 5, corner_deg: 55.0 }).unwrap();
        assert!(p.closed);
        assert!(p.segs.len() <= 8, "{} segs", p.segs.len());
        assert!(p.segs.iter().all(|s| matches!(s, Seg::Cubic(..))));
    }
}
