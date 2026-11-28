//! Small raster toolbox: binary bitmaps, connected components, morphology,
//! blurs, Otsu, marching squares and polyline simplification.

use image::GrayImage;

pub type Pt = (f32, f32);

/// Binary bitmap, one byte per pixel (0 or 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bin {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Bin {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, data: vec![0; w * h] }
    }

    #[inline]
    pub fn get(&self, x: isize, y: isize) -> u8 {
        if x < 0 || y < 0 || x >= self.w as isize || y >= self.h as isize {
            0
        } else {
            self.data[y as usize * self.w + x as usize]
        }
    }

    pub fn count(&self) -> usize {
        self.data.iter().filter(|&&v| v != 0).count()
    }

    /// `pred(value)` decides which grey pixels are set.
    pub fn from_gray(img: &GrayImage, pred: impl Fn(u8) -> bool) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        Self { w, h, data: img.as_raw().iter().map(|&v| pred(v) as u8).collect() }
    }

    /// 255 for set pixels, 0 otherwise.
    pub fn to_gray(&self) -> GrayImage {
        GrayImage::from_raw(self.w as u32, self.h as u32, self.data.iter().map(|&v| if v != 0 { 255 } else { 0 }).collect())
            .expect("size")
    }

    /// Black ink (set pixels) on white, for debugging dumps.
    pub fn to_ink_gray(&self) -> GrayImage {
        GrayImage::from_raw(self.w as u32, self.h as u32, self.data.iter().map(|&v| if v != 0 { 0 } else { 255 }).collect())
            .expect("size")
    }

    pub fn clear_border(&mut self, width: usize) {
        let (w, h) = (self.w, self.h);
        for y in 0..h {
            for x in 0..w {
                if x < width || y < width || x + width >= w || y + width >= h {
                    self.data[y * w + x] = 0;
                }
            }
        }
    }
}

/// Connected components of pixels where `pred(i)` holds.
/// Returns the label image (0 = none, 1.. = component) and the sizes (index = label).
pub fn label_components(w: usize, h: usize, conn8: bool, pred: impl Fn(usize) -> bool) -> (Vec<u32>, Vec<usize>) {
    let n = w * h;
    let mut labels = vec![0u32; n];
    let mut sizes = vec![0usize];
    let mut stack: Vec<usize> = Vec::new();
    for s in 0..n {
        if labels[s] != 0 || !pred(s) {
            continue;
        }
        let id = sizes.len() as u32;
        let mut size = 0;
        labels[s] = id;
        stack.push(s);
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    if (dx == 0 && dy == 0) || (!conn8 && dx != 0 && dy != 0) {
                        continue;
                    }
                    let (xx, yy) = (x + dx, y + dy);
                    if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if labels[j] == 0 && pred(j) {
                        labels[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
        sizes.push(size);
    }
    (labels, sizes)
}

/// Removes 8-connected set components smaller than `min_area`.
pub fn remove_small(bin: &mut Bin, min_area: usize) {
    let (labels, sizes) = label_components(bin.w, bin.h, true, |i| bin.data[i] != 0);
    for (i, v) in bin.data.iter_mut().enumerate() {
        let l = labels[i] as usize;
        if l != 0 && sizes[l] < min_area {
            *v = 0;
        }
    }
}

/// Fills 4-connected background regions that don't touch the border and are smaller than `max_area`.
pub fn fill_holes(bin: &mut Bin, max_area: usize) {
    let (w, h) = (bin.w, bin.h);
    let (labels, sizes) = label_components(w, h, false, |i| bin.data[i] == 0);
    let mut border = vec![false; sizes.len()];
    for x in 0..w {
        border[labels[x] as usize] = true;
        border[labels[(h - 1) * w + x] as usize] = true;
    }
    for y in 0..h {
        border[labels[y * w] as usize] = true;
        border[labels[y * w + w - 1] as usize] = true;
    }
    for (i, v) in bin.data.iter_mut().enumerate() {
        let l = labels[i] as usize;
        if l != 0 && !border[l] && sizes[l] < max_area {
            *v = 1;
        }
    }
}

/// Square structuring element of radius `r`, separable, O(n) per pass.
fn morph(bin: &Bin, r: usize, dilate: bool) -> Bin {
    if r == 0 {
        return bin.clone();
    }
    let (w, h) = (bin.w, bin.h);
    let outside = if dilate { 0u8 } else { 1u8 };
    let pass = |src: &[u8], len: usize, stride: usize, count: usize, base: &dyn Fn(usize) -> usize, dst: &mut [u8]| {
        // `count` lines of length `len`; element k of line l is at base(l) + k*stride
        for l in 0..count {
            let b = base(l);
            let at = |k: isize| -> u8 {
                if k < 0 || k >= len as isize { outside } else { src[b + k as usize * stride] }
            };
            // running sum of set pixels in window [k-r, k+r]
            let mut sum: isize = 0;
            for k in -(r as isize)..=(r as isize) {
                sum += at(k) as isize;
            }
            let win = 2 * r as isize + 1;
            for k in 0..len as isize {
                let v = if dilate { sum > 0 } else { sum == win };
                dst[b + k as usize * stride] = v as u8;
                sum += at(k + r as isize + 1) as isize - at(k - r as isize) as isize;
            }
        }
    };
    let mut tmp = vec![0u8; w * h];
    pass(&bin.data, w, 1, h, &|l| l * w, &mut tmp);
    let mut out = vec![0u8; w * h];
    pass(&tmp, h, w, w, &|l| l, &mut out);
    Bin { w, h, data: out }
}

pub fn dilate(bin: &Bin, r: usize) -> Bin {
    morph(bin, r, true)
}
pub fn erode(bin: &Bin, r: usize) -> Bin {
    morph(bin, r, false)
}

/// Separable Gaussian blur of a float plane (edge-clamped).
pub fn gaussian_blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 {
        return src.to_vec();
    }
    let rad = (sigma * 3.0).ceil() as isize;
    let mut k: Vec<f32> = (-rad..=rad).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let s: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= s);
    let mut tmp = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (j, kv) in k.iter().enumerate() {
                let xx = (x as isize + j as isize - rad).clamp(0, w as isize - 1) as usize;
                acc += src[y * w + xx] * kv;
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (j, kv) in k.iter().enumerate() {
                let yy = (y as isize + j as isize - rad).clamp(0, h as isize - 1) as usize;
                acc += tmp[yy * w + x] * kv;
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Otsu threshold over an 8-bit histogram; returns t such that pixels <= t are "dark".
pub fn otsu(img: &GrayImage) -> u8 {
    let mut hist = [0f64; 256];
    for &v in img.as_raw() {
        hist[v as usize] += 1.0;
    }
    let n: f64 = hist.iter().sum();
    let sum_all: f64 = hist.iter().enumerate().map(|(i, c)| i as f64 * c).sum();
    let (mut wb, mut sb, mut best_t, mut best_v) = (0.0, 0.0, 127u8, -1.0);
    for t in 0..256 {
        wb += hist[t];
        if wb == 0.0 {
            continue;
        }
        let wf = n - wb;
        if wf == 0.0 {
            break;
        }
        sb += t as f64 * hist[t];
        let (mb, mf) = (sb / wb, (sum_all - sb) / wf);
        let v = wb * wf * (mb - mf) * (mb - mf);
        if v > best_v {
            best_v = v;
            best_t = t as u8;
        }
    }
    best_t
}

/// Marching squares over a blurred binary mask: closed sub-pixel contours
/// (pixel-centre coordinates). Ported from the PixTrace JS engine.
///
/// `pad` px of zero padding are added first so subjects touching the border still close
/// (the lab uses 4; 1 px was a bug inherited from the JS engine: the blur leaks past it).
pub fn mask_contours(mask: &Bin, blur_sigma: f32, pad: usize) -> Vec<Vec<Pt>> {
    let (w, h) = (mask.w, mask.h);
    let pad = pad.max(1);
    let (ww, hh) = (w + 2 * pad, h + 2 * pad);
    let mut f = vec![0f32; ww * hh];
    for y in 0..h {
        for x in 0..w {
            f[(y + pad) * ww + x + pad] = mask.data[y * w + x] as f32;
        }
    }
    let v = gaussian_blur(&f, ww, hh, blur_sigma);
    let iso = 0.5 + 1e-4;
    let interp = |x0: f32, y0: f32, v0: f32, x1: f32, y1: f32, v1: f32| -> Pt {
        let t = (iso - v0) / (v1 - v0);
        (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
    };
    // edge id -> (start point, end point, end edge id)
    let mut segs: std::collections::HashMap<usize, (Pt, usize)> = std::collections::HashMap::new();
    let mut order: Vec<usize> = Vec::new();
    for y in 0..hh - 1 {
        for x in 0..ww - 1 {
            let a = v[y * ww + x];
            let b = v[y * ww + x + 1];
            let c = v[(y + 1) * ww + x + 1];
            let d = v[(y + 1) * ww + x];
            let idx = ((a > iso) as u8) << 3 | ((b > iso) as u8) << 2 | ((c > iso) as u8) << 1 | (d > iso) as u8;
            if idx == 0 || idx == 15 {
                continue;
            }
            let (xf, yf) = (x as f32, y as f32);
            let top = || (interp(xf, yf, a, xf + 1.0, yf, b), (y * ww + x) * 2);
            let bottom = || (interp(xf, yf + 1.0, d, xf + 1.0, yf + 1.0, c), ((y + 1) * ww + x) * 2);
            let left = || (interp(xf, yf, a, xf, yf + 1.0, d), (y * ww + x) * 2 + 1);
            let right = || (interp(xf + 1.0, yf, b, xf + 1.0, yf + 1.0, c), (y * ww + x + 1) * 2 + 1);
            let mut push = |s: (Pt, usize), e: (Pt, usize)| {
                segs.insert(s.1, (s.0, e.1));
                order.push(s.1);
            };
            match idx {
                1 => push(left(), bottom()),
                2 => push(bottom(), right()),
                3 => push(left(), right()),
                4 => push(right(), top()),
                5 => {
                    push(left(), top());
                    push(right(), bottom());
                }
                6 => push(bottom(), top()),
                7 => push(left(), top()),
                8 => push(top(), left()),
                9 => push(top(), bottom()),
                10 => {
                    push(top(), right());
                    push(bottom(), left());
                }
                11 => push(top(), right()),
                12 => push(right(), left()),
                13 => push(right(), bottom()),
                14 => push(bottom(), left()),
                _ => {}
            }
        }
    }
    let mut used = std::collections::HashSet::new();
    let mut loops = Vec::new();
    for &k0 in &order {
        if used.contains(&k0) {
            continue;
        }
        let mut lp = Vec::new();
        let mut k = k0;
        while let Some(&(p, next)) = segs.get(&k) {
            if !used.insert(k) {
                break;
            }
            lp.push((p.0 - pad as f32, p.1 - pad as f32));
            k = next;
        }
        if lp.len() > 8 && k == k0 {
            loops.push(lp);
        }
    }
    loops
}

/// Ramer-Douglas-Peucker on an open polyline.
pub fn rdp(pts: &[Pt], eps: f32) -> Vec<Pt> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (ax, ay) = pts[a];
        let (bx, by) = pts[b];
        let (dx, dy) = (bx - ax, by - ay);
        let l = (dx * dx + dy * dy).sqrt();
        let mut md = -1.0;
        let mut mi = 0;
        for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = if l < 1e-9 {
                ((p.0 - ax).powi(2) + (p.1 - ay).powi(2)).sqrt()
            } else {
                ((p.0 - ax) * dy - (p.1 - ay) * dx).abs() / l
            };
            if d > md {
                md = d;
                mi = i;
            }
        }
        if md > eps {
            keep[mi] = true;
            stack.push((a, mi));
            stack.push((mi, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// RDP on a closed loop (no repeated closing point in input or output).
pub fn rdp_closed(lp: &[Pt], eps: f32) -> Vec<Pt> {
    if lp.len() < 4 {
        return lp.to_vec();
    }
    let p0 = lp[0];
    let far = (0..lp.len())
        .max_by(|&i, &j| {
            let di = (lp[i].0 - p0.0).powi(2) + (lp[i].1 - p0.1).powi(2);
            let dj = (lp[j].0 - p0.0).powi(2) + (lp[j].1 - p0.1).powi(2);
            di.total_cmp(&dj)
        })
        .unwrap_or(0);
    let a = rdp(&lp[..=far], eps);
    let mut second: Vec<Pt> = lp[far..].to_vec();
    second.push(p0);
    let b = rdp(&second, eps);
    let mut out = a;
    out.extend_from_slice(&b[1..b.len() - 1]);
    out
}

pub fn poly_len(p: &[Pt]) -> f32 {
    p.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morphology_roundtrip() {
        let mut b = Bin::new(20, 20);
        for y in 5..15 {
            for x in 5..15 {
                b.data[y * 20 + x] = 1;
            }
        }
        let d = dilate(&b, 2);
        assert_eq!(d.count(), 14 * 14);
        let e = erode(&d, 2);
        assert_eq!(e, b);
    }

    #[test]
    fn holes_and_specks() {
        let mut b = Bin::new(30, 30);
        for y in 2..28 {
            for x in 2..28 {
                b.data[y * 30 + x] = 1;
            }
        }
        b.data[15 * 30 + 15] = 0; // pinhole
        b.data[0] = 1; // speck
        fill_holes(&mut b, 10);
        remove_small(&mut b, 5);
        assert_eq!(b.count(), 26 * 26);
    }

    #[test]
    fn contour_of_square() {
        let mut b = Bin::new(40, 40);
        for y in 10..30 {
            for x in 10..30 {
                b.data[y * 40 + x] = 1;
            }
        }
        let loops = mask_contours(&b, 1.0, 4);
        assert_eq!(loops.len(), 1);
        // a subject touching the border still yields one closed loop
        let mut e = Bin::new(40, 40);
        for y in 0..40 {
            for x in 0..20 {
                e.data[y * 40 + x] = 1;
            }
        }
        assert_eq!(mask_contours(&e, 1.2, 4).len(), 1);
        assert_eq!(loops.len(), 1);
        let s = rdp_closed(&loops[0], 0.8);
        assert!(s.len() >= 4 && s.len() < 20, "{}", s.len());
    }
}
