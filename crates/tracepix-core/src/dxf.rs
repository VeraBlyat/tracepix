//! SVG -> DXF (AutoCAD 2000 / AC1015, ASCII). Ported from the PixTrace JS exporter
//! (validated with ezdxf) and extended with exact elliptical-arc conversion.
//!
//! * Each SVG `<path>`/`<polyline>`/`<polygon>`/`<line>`/`<rect>` becomes DXF geometry.
//! * Runs of straight segments become LWPOLYLINE (or LINE for a single segment);
//!   runs of cubic Béziers become one degree-3 SPLINE (Bézier control points with a
//!   clamped knot vector and triple interior knots), so curves stay exact in CAD.
//! * Layers follow the enclosing group id: "outline"/"cutout" -> CUTOUT_OUTLINE,
//!   "mask" -> MASK, everything else -> LINES. All three layers are always defined.
//! * Y is flipped (SVG y-down -> CAD y-up); units are SVG user units.

use std::fmt::Write;

type P = (f64, f64);

#[derive(Clone, Debug, PartialEq)]
enum PSeg {
    L(P, P),
    C(P, P, P, P),
}

#[derive(Clone, Debug)]
struct SubPath {
    segs: Vec<PSeg>,
    closed: bool,
}

#[derive(Clone, Debug)]
enum ShapeGeom {
    D(String),
    Points(Vec<P>, bool),
}

#[derive(Clone, Debug)]
struct Shape {
    layer: &'static str,
    geom: ShapeGeom,
}

pub const LAYER_LINES: &str = "LINES";
pub const LAYER_OUTLINE: &str = "CUTOUT_OUTLINE";
pub const LAYER_MASK: &str = "MASK";

// ------------------------------------------------------------------ SVG scanning

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && !(b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] == b':') {
            i += 1;
        }
        let ns = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_' | b':' | b'.')) {
            i += 1;
        }
        let name = &s[ns..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || !(b[i] == b'"' || b[i] == b'\'') {
            continue;
        }
        let q = b[i];
        i += 1;
        let vs = i;
        while i < b.len() && b[i] != q {
            i += 1;
        }
        out.push((name.to_string(), s[vs..i.min(b.len())].to_string()));
        i += 1;
    }
    out
}

fn attr<'a>(a: &'a [(String, String)], k: &str) -> Option<&'a str> {
    a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

fn num_attr(a: &[(String, String)], k: &str) -> f64 {
    attr(a, k).and_then(|v| v.trim().trim_end_matches("px").parse().ok()).unwrap_or(0.0)
}

fn layer_for(stack: &[String]) -> &'static str {
    for id in stack.iter().rev() {
        let id = id.to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        if id.contains("outline") || id.contains("cutout") {
            return LAYER_OUTLINE;
        }
        if id.contains("mask") {
            return LAYER_MASK;
        }
    }
    LAYER_LINES
}

fn numbers(s: &str) -> Vec<f64> {
    tokenize(s).into_iter().filter_map(|t| if let Tok::N(v) = t { Some(v) } else { None }).collect()
}

/// Returns the shapes and the height used to flip Y.
fn extract_shapes(svg: &str) -> (Vec<Shape>, f64) {
    // strip comments
    let mut text = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(a) = rest.find("<!--") {
        text.push_str(&rest[..a]);
        match rest[a..].find("-->") {
            Some(b) => rest = &rest[a + b + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    text.push_str(rest);

    let mut shapes = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut view_box: Option<Vec<f64>> = None;
    let mut height: Option<f64> = None;
    let mut pos = 0;
    let t = text.as_str();
    while let Some(lt) = t[pos..].find('<') {
        let start = pos + lt;
        let Some(gt) = t[start..].find('>') else { break };
        let end = start + gt;
        pos = end + 1;
        let inner = t[start + 1..end].trim();
        if inner.starts_with('?') || inner.starts_with('!') {
            continue;
        }
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/').trim();
        let self_close = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
        let tag = inner[..name_end].to_ascii_lowercase();
        let tag = tag.rsplit(':').next().unwrap_or("").to_string();
        if closing {
            if matches!(tag.as_str(), "g" | "svg" | "a") {
                stack.pop();
            }
            continue;
        }
        let a = parse_attrs(&inner[name_end..]);
        match tag.as_str() {
            "svg" => {
                if let Some(vb) = attr(&a, "viewBox") {
                    view_box = Some(numbers(vb));
                }
                if attr(&a, "height").is_some() {
                    height = Some(num_attr(&a, "height"));
                }
                if !self_close {
                    stack.push(attr(&a, "id").unwrap_or("").to_string());
                }
            }
            "g" | "a" => {
                if !self_close {
                    stack.push(attr(&a, "id").or_else(|| attr(&a, "class")).unwrap_or("").to_string());
                }
            }
            "defs" | "clippath" | "mask" | "symbol" | "pattern" | "marker" => {
                if !self_close {
                    // skip non-rendered content up to the matching close tag
                    let close = format!("</{}", &inner[..name_end]);
                    if let Some(e) = t[pos..].find(&close) {
                        pos += e + close.len();
                    }
                }
            }
            _ => {
                let layer = match attr(&a, "id") {
                    Some(id) if id.to_ascii_lowercase().contains("mask") => LAYER_MASK,
                    _ => layer_for(&stack),
                };
                match tag.as_str() {
                    "path" => {
                        if let Some(d) = attr(&a, "d") {
                            shapes.push(Shape { layer, geom: ShapeGeom::D(d.to_string()) });
                        }
                    }
                    "polyline" | "polygon" => {
                        if let Some(p) = attr(&a, "points") {
                            let n = numbers(p);
                            let pts: Vec<P> = n.chunks_exact(2).map(|c| (c[0], c[1])).collect();
                            shapes.push(Shape { layer, geom: ShapeGeom::Points(pts, tag == "polygon") });
                        }
                    }
                    "line" => {
                        let pts = vec![(num_attr(&a, "x1"), num_attr(&a, "y1")), (num_attr(&a, "x2"), num_attr(&a, "y2"))];
                        shapes.push(Shape { layer, geom: ShapeGeom::Points(pts, false) });
                    }
                    "rect" => {
                        let (x, y, w, h) = (num_attr(&a, "x"), num_attr(&a, "y"), num_attr(&a, "width"), num_attr(&a, "height"));
                        if w > 0.0 && h > 0.0 {
                            shapes.push(Shape { layer, geom: ShapeGeom::Points(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true) });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let flip = match view_box {
        Some(vb) if vb.len() == 4 => vb[1] * 2.0 + vb[3],
        _ => height.unwrap_or(0.0),
    };
    (shapes, flip)
}

// ------------------------------------------------------------------ path data

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    C(u8),
    N(f64),
}

fn tokenize(d: &str) -> Vec<Tok> {
    let b = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() && !matches!(c, b'e' | b'E') {
            out.push(Tok::C(c));
            i += 1;
        } else if c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.') {
            let s = i;
            if matches!(c, b'-' | b'+') {
                i += 1;
            }
            let mut seen_dot = false;
            while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && !seen_dot)) {
                seen_dot |= b[i] == b'.';
                i += 1;
            }
            if i < b.len() && matches!(b[i], b'e' | b'E') {
                let save = i;
                i += 1;
                if i < b.len() && matches!(b[i], b'-' | b'+') {
                    i += 1;
                }
                if i < b.len() && b[i].is_ascii_digit() {
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    i = save;
                }
            }
            if let Ok(v) = d[s..i].parse::<f64>() {
                out.push(Tok::N(v));
            }
            if i == s {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Elliptical arc (SVG endpoint parameterisation) -> cubic Béziers.
fn arc_to_cubics(p0: P, rx: f64, ry: f64, phi_deg: f64, large: bool, sweep: bool, p1: P) -> Vec<PSeg> {
    if (p0.0 - p1.0).abs() < 1e-12 && (p0.1 - p1.1).abs() < 1e-12 {
        return vec![];
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-12 || ry < 1e-12 {
        return vec![PSeg::L(p0, p1)];
    }
    let phi = phi_deg.to_radians();
    let (cs, sn) = (phi.cos(), phi.sin());
    let dx = (p0.0 - p1.0) / 2.0;
    let dy = (p0.1 - p1.1) / 2.0;
    let x1p = cs * dx + sn * dy;
    let y1p = -sn * dx + cs * dy;
    let lam = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
    if lam > 1.0 {
        rx *= lam.sqrt();
        ry *= lam.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut co = (num / den).max(0.0).sqrt();
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1p / ry;
    let cyp = -co * ry * x1p / rx;
    let cx = cs * cxp - sn * cyp + (p0.0 + p1.0) / 2.0;
    let cy = sn * cxp + cs * cyp + (p0.1 + p1.1) / 2.0;
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        a
    };
    let t1 = ang(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dt = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !sweep && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f64::consts::TAU;
    }
    let n = (dt.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dt / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let pt = |t: f64| {
        let (x, y) = (rx * t.cos(), ry * t.sin());
        (cs * x - sn * y + cx, sn * x + cs * y + cy)
    };
    let der = |t: f64| {
        let (x, y) = (-rx * t.sin(), ry * t.cos());
        (cs * x - sn * y, sn * x + cs * y)
    };
    let mut out = Vec::new();
    let mut a = p0;
    for i in 0..n {
        let ta = t1 + step * i as f64;
        let tb = ta + step;
        let b = if i == n - 1 { p1 } else { pt(tb) };
        let (da, db) = (der(ta), der(tb));
        out.push(PSeg::C(a, (a.0 + k * da.0, a.1 + k * da.1), (b.0 - k * db.0, b.1 - k * db.1), b));
        a = b;
    }
    out
}

fn parse_path(d: &str) -> Vec<SubPath> {
    let toks = tokenize(d);
    let mut i = 0;
    let mut cmd: u8 = 0;
    let (mut cx, mut cy, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0);
    let mut last_c: Option<P> = None;
    let mut last_q: Option<P> = None;
    let mut subs: Vec<SubPath> = Vec::new();
    let mut open = false;
    macro_rules! num {
        () => {{
            match toks.get(i) {
                Some(Tok::N(v)) => {
                    i += 1;
                    *v
                }
                _ => break,
            }
        }};
    }
    let ensure = |subs: &mut Vec<SubPath>, open: &mut bool| {
        if !*open {
            subs.push(SubPath { segs: vec![], closed: false });
            *open = true;
        }
    };
    while i < toks.len() {
        match toks[i] {
            Tok::C(c) => {
                cmd = c;
                i += 1;
            }
            Tok::N(_) if cmd == 0 => {
                i += 1;
                continue;
            }
            _ => {}
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let x = num!() + ox;
                let y = num!() + oy;
                cx = x;
                cy = y;
                sx = x;
                sy = y;
                subs.push(SubPath { segs: vec![], closed: false });
                open = true;
                cmd = if rel { b'l' } else { b'L' };
                last_c = None;
                last_q = None;
            }
            b'L' | b'H' | b'V' => {
                let (x, y) = match cmd.to_ascii_uppercase() {
                    b'L' => {
                        let x = num!() + ox;
                        (x, num!() + oy)
                    }
                    b'H' => (num!() + ox, cy),
                    _ => (cx, num!() + oy),
                };
                ensure(&mut subs, &mut open);
                subs.last_mut().unwrap().segs.push(PSeg::L((cx, cy), (x, y)));
                cx = x;
                cy = y;
                last_c = None;
                last_q = None;
            }
            b'C' | b'S' => {
                let c1 = if cmd.to_ascii_uppercase() == b'C' {
                    let x = num!() + ox;
                    (x, num!() + oy)
                } else {
                    last_c.map(|l| (2.0 * cx - l.0, 2.0 * cy - l.1)).unwrap_or((cx, cy))
                };
                let c2x = num!() + ox;
                let c2 = (c2x, num!() + oy);
                let px = num!() + ox;
                let p = (px, num!() + oy);
                ensure(&mut subs, &mut open);
                subs.last_mut().unwrap().segs.push(PSeg::C((cx, cy), c1, c2, p));
                cx = p.0;
                cy = p.1;
                last_c = Some(c2);
                last_q = None;
            }
            b'Q' | b'T' => {
                let q = if cmd.to_ascii_uppercase() == b'Q' {
                    let x = num!() + ox;
                    (x, num!() + oy)
                } else {
                    last_q.map(|l| (2.0 * cx - l.0, 2.0 * cy - l.1)).unwrap_or((cx, cy))
                };
                let px = num!() + ox;
                let p = (px, num!() + oy);
                let c1 = (cx + 2.0 / 3.0 * (q.0 - cx), cy + 2.0 / 3.0 * (q.1 - cy));
                let c2 = (p.0 + 2.0 / 3.0 * (q.0 - p.0), p.1 + 2.0 / 3.0 * (q.1 - p.1));
                ensure(&mut subs, &mut open);
                subs.last_mut().unwrap().segs.push(PSeg::C((cx, cy), c1, c2, p));
                cx = p.0;
                cy = p.1;
                last_q = Some(q);
                last_c = None;
            }
            b'A' => {
                let rx = num!();
                let ry = num!();
                let rot = num!();
                let large = num!() != 0.0;
                let sweep = num!() != 0.0;
                let px = num!() + ox;
                let p = (px, num!() + oy);
                ensure(&mut subs, &mut open);
                let segs = arc_to_cubics((cx, cy), rx, ry, rot, large, sweep, p);
                subs.last_mut().unwrap().segs.extend(segs);
                cx = p.0;
                cy = p.1;
                last_c = None;
                last_q = None;
            }
            b'Z' => {
                if open {
                    let sp = subs.last_mut().unwrap();
                    if (cx - sx).hypot(cy - sy) > 1e-9 {
                        sp.segs.push(PSeg::L((cx, cy), (sx, sy)));
                    }
                    sp.closed = true;
                }
                open = false;
                cx = sx;
                cy = sy;
                last_c = None;
                last_q = None;
                while matches!(toks.get(i), Some(Tok::N(_))) {
                    i += 1;
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    subs.retain(|s| !s.segs.is_empty());
    subs
}

// ------------------------------------------------------------------ DXF writing

enum Ent {
    Poly { layer: &'static str, pts: Vec<P>, closed: bool },
    Spline { layer: &'static str, cps: Vec<P>, nseg: usize },
}

struct W {
    out: String,
    handle: u32,
}

impl W {
    fn h(&mut self) -> String {
        let s = format!("{:X}", self.handle);
        self.handle += 1;
        s
    }
    fn g(&mut self, code: i32, v: impl std::fmt::Display) {
        let _ = write!(self.out, "{code}\r\n{v}\r\n");
    }
}

fn n(v: f64) -> String {
    let r = (v * 1e6).round() / 1e6;
    let r = if r == 0.0 { 0.0 } else { r };
    if r.fract() == 0.0 { format!("{r:.1}") } else { format!("{r}") }
}

/// DXF (AC1015 / R2000): layers LINES, CUTOUT_OUTLINE, MASK; SPLINE for curves.
pub fn svg_to_dxf(svg: &str) -> anyhow::Result<Vec<u8>> {
    if !svg.contains("<svg") {
        anyhow::bail!("not an SVG document");
    }
    let (shapes, flip_h) = extract_shapes(svg);
    let fy = |p: P| (p.0, flip_h - p.1);
    let mut ents: Vec<Ent> = Vec::new();
    for s in &shapes {
        match &s.geom {
            ShapeGeom::Points(pts, closed) => {
                if pts.len() >= 2 {
                    ents.push(Ent::Poly { layer: s.layer, pts: pts.iter().map(|&p| fy(p)).collect(), closed: *closed });
                }
            }
            ShapeGeom::D(d) => {
                for sub in parse_path(d) {
                    // group consecutive segments of the same kind
                    let mut runs: Vec<(bool, Vec<&PSeg>)> = Vec::new();
                    for seg in &sub.segs {
                        let is_c = matches!(seg, PSeg::C(..));
                        match runs.last_mut() {
                            Some((c, v)) if *c == is_c => v.push(seg),
                            _ => runs.push((is_c, vec![seg])),
                        }
                    }
                    let only_lines = runs.len() == 1 && !runs[0].0;
                    for (is_c, run) in runs {
                        if !is_c {
                            let mut pts: Vec<P> = Vec::with_capacity(run.len() + 1);
                            if let PSeg::L(a, _) = run[0] {
                                pts.push(fy(*a));
                            }
                            for sg in &run {
                                if let PSeg::L(_, b) = sg {
                                    pts.push(fy(*b));
                                }
                            }
                            let mut closed = false;
                            if only_lines && sub.closed && pts.len() > 2 {
                                closed = true;
                                pts.pop();
                            }
                            if pts.len() >= 2 {
                                ents.push(Ent::Poly { layer: s.layer, pts, closed });
                            }
                        } else {
                            let mut cps = Vec::with_capacity(run.len() * 3 + 1);
                            if let PSeg::C(a, ..) = run[0] {
                                cps.push(fy(*a));
                            }
                            for sg in &run {
                                if let PSeg::C(_, c1, c2, p) = sg {
                                    cps.extend([fy(*c1), fy(*c2), fy(*p)]);
                                }
                            }
                            ents.push(Ent::Spline { layer: s.layer, cps, nseg: run.len() });
                        }
                    }
                }
            }
        }
    }

    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for e in &ents {
        let pts = match e {
            Ent::Poly { pts, .. } => pts,
            Ent::Spline { cps, .. } => cps,
        };
        for &(x, y) in pts {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if !min_x.is_finite() {
        (min_x, min_y, max_x, max_y) = (0.0, 0.0, 1.0, 1.0);
    }

    let mut w = W { out: String::with_capacity(4096 + ents.len() * 400), handle: 0x100 };
    // Fixed handles for table/structure objects.
    const VPORT_T: &str = "8";
    const LTYPE_T: &str = "5";
    const LAYER_T: &str = "2";
    const STYLE_T: &str = "3";
    const VIEW_T: &str = "6";
    const UCS_T: &str = "7";
    const APPID_T: &str = "9";
    const DIMSTYLE_T: &str = "A";
    const BR_T: &str = "1";
    const ROOT_DICT: &str = "C";
    const GROUP_DICT: &str = "D";
    const MS_BR: &str = "1F";
    const PS_BR: &str = "1B";

    // HEADER
    w.g(0, "SECTION");
    w.g(2, "HEADER");
    w.g(9, "$ACADVER");
    w.g(1, "AC1015");
    w.g(9, "$DWGCODEPAGE");
    w.g(3, "ANSI_1252");
    w.g(9, "$INSBASE");
    w.g(10, "0.0");
    w.g(20, "0.0");
    w.g(30, "0.0");
    w.g(9, "$EXTMIN");
    w.g(10, n(min_x));
    w.g(20, n(min_y));
    w.g(30, "0.0");
    w.g(9, "$EXTMAX");
    w.g(10, n(max_x));
    w.g(20, n(max_y));
    w.g(30, "0.0");
    w.g(9, "$LIMMIN");
    w.g(10, "0.0");
    w.g(20, "0.0");
    w.g(9, "$LIMMAX");
    w.g(10, n(max_x));
    w.g(20, n(max_y));
    w.g(9, "$INSUNITS");
    w.g(70, 0);
    w.g(9, "$MEASUREMENT");
    w.g(70, 1);
    w.g(9, "$HANDSEED");
    w.g(5, "__HANDSEED__");
    w.g(0, "ENDSEC");

    // CLASSES
    w.g(0, "SECTION");
    w.g(2, "CLASSES");
    w.g(0, "ENDSEC");

    // TABLES
    w.g(0, "SECTION");
    w.g(2, "TABLES");
    let table_start = |w: &mut W, name: &str, handle: &str, count: usize| {
        w.g(0, "TABLE");
        w.g(2, name);
        w.g(5, handle);
        w.g(330, "0");
        w.g(100, "AcDbSymbolTable");
        w.g(70, count);
    };
    table_start(&mut w, "VPORT", VPORT_T, 1);
    w.g(0, "VPORT");
    w.g(5, "29");
    w.g(330, VPORT_T);
    w.g(100, "AcDbSymbolTableRecord");
    w.g(100, "AcDbViewportTableRecord");
    w.g(2, "*ACTIVE");
    w.g(70, 0);
    for (c, v) in [(10, "0.0"), (20, "0.0"), (11, "1.0"), (21, "1.0")] {
        w.g(c, v);
    }
    w.g(12, n((min_x + max_x) / 2.0));
    w.g(22, n((min_y + max_y) / 2.0));
    for (c, v) in [
        (13, "0.0"),
        (23, "0.0"),
        (14, "10.0"),
        (24, "10.0"),
        (15, "10.0"),
        (25, "10.0"),
        (16, "0.0"),
        (26, "0.0"),
        (36, "1.0"),
        (17, "0.0"),
        (27, "0.0"),
        (37, "0.0"),
    ] {
        w.g(c, v);
    }
    w.g(40, n(((max_y - min_y) * 1.1).max(1.0)));
    w.g(41, n(((max_x - min_x) / (max_y - min_y).max(1e-9)).max(0.1)));
    for (c, v) in [(42, "50.0"), (43, "0.0"), (44, "0.0"), (50, "0.0"), (51, "0.0")] {
        w.g(c, v);
    }
    for (c, v) in [(71, 0), (72, 1000), (73, 1), (74, 3), (75, 0), (76, 0), (77, 0), (78, 0)] {
        w.g(c, v);
    }
    w.g(0, "ENDTAB");
    // LTYPE
    table_start(&mut w, "LTYPE", LTYPE_T, 3);
    for (hd, name, desc) in [("14", "ByBlock", ""), ("15", "ByLayer", ""), ("16", "Continuous", "Solid line")] {
        w.g(0, "LTYPE");
        w.g(5, hd);
        w.g(330, LTYPE_T);
        w.g(100, "AcDbSymbolTableRecord");
        w.g(100, "AcDbLinetypeTableRecord");
        w.g(2, name);
        w.g(70, 0);
        w.g(3, desc);
        w.g(72, 65);
        w.g(73, 0);
        w.g(40, "0.0");
    }
    w.g(0, "ENDTAB");
    // LAYER
    let layers: [(&str, i32); 4] = [("0", 7), (LAYER_LINES, 7), (LAYER_OUTLINE, 1), (LAYER_MASK, 8)];
    table_start(&mut w, "LAYER", LAYER_T, layers.len());
    for (name, color) in layers {
        w.g(0, "LAYER");
        let hd = if name == "0" { "10".to_string() } else { w.h() };
        w.g(5, hd);
        w.g(330, LAYER_T);
        w.g(100, "AcDbSymbolTableRecord");
        w.g(100, "AcDbLayerTableRecord");
        w.g(2, name);
        w.g(70, 0);
        w.g(62, color);
        w.g(6, "Continuous");
        w.g(370, -3);
        w.g(390, "F");
    }
    w.g(0, "ENDTAB");
    // STYLE
    table_start(&mut w, "STYLE", STYLE_T, 1);
    w.g(0, "STYLE");
    w.g(5, "11");
    w.g(330, STYLE_T);
    w.g(100, "AcDbSymbolTableRecord");
    w.g(100, "AcDbTextStyleTableRecord");
    w.g(2, "Standard");
    w.g(70, 0);
    w.g(40, "0.0");
    w.g(41, "1.0");
    w.g(50, "0.0");
    w.g(71, 0);
    w.g(42, "2.5");
    w.g(3, "txt");
    w.g(4, "");
    w.g(0, "ENDTAB");
    // VIEW, UCS (empty)
    table_start(&mut w, "VIEW", VIEW_T, 0);
    w.g(0, "ENDTAB");
    table_start(&mut w, "UCS", UCS_T, 0);
    w.g(0, "ENDTAB");
    // APPID
    table_start(&mut w, "APPID", APPID_T, 1);
    w.g(0, "APPID");
    w.g(5, "12");
    w.g(330, APPID_T);
    w.g(100, "AcDbSymbolTableRecord");
    w.g(100, "AcDbRegAppTableRecord");
    w.g(2, "ACAD");
    w.g(70, 0);
    w.g(0, "ENDTAB");
    // DIMSTYLE
    w.g(0, "TABLE");
    w.g(2, "DIMSTYLE");
    w.g(5, DIMSTYLE_T);
    w.g(330, "0");
    w.g(100, "AcDbSymbolTable");
    w.g(70, 1);
    w.g(100, "AcDbDimStyleTable");
    w.g(71, 0);
    w.g(0, "DIMSTYLE");
    w.g(105, "27");
    w.g(330, DIMSTYLE_T);
    w.g(100, "AcDbSymbolTableRecord");
    w.g(100, "AcDbDimStyleTableRecord");
    w.g(2, "Standard");
    w.g(70, 0);
    w.g(0, "ENDTAB");
    // BLOCK_RECORD
    table_start(&mut w, "BLOCK_RECORD", BR_T, 2);
    for (hd, name) in [(MS_BR, "*Model_Space"), (PS_BR, "*Paper_Space")] {
        w.g(0, "BLOCK_RECORD");
        w.g(5, hd);
        w.g(330, BR_T);
        w.g(100, "AcDbSymbolTableRecord");
        w.g(100, "AcDbBlockTableRecord");
        w.g(2, name);
        w.g(340, "0");
    }
    w.g(0, "ENDTAB");
    w.g(0, "ENDSEC");

    // BLOCKS
    w.g(0, "SECTION");
    w.g(2, "BLOCKS");
    for (bh, eh, owner, name, ps) in [("20", "21", MS_BR, "*Model_Space", false), ("1C", "1D", PS_BR, "*Paper_Space", true)] {
        w.g(0, "BLOCK");
        w.g(5, bh);
        w.g(330, owner);
        w.g(100, "AcDbEntity");
        if ps {
            w.g(67, 1);
        }
        w.g(8, "0");
        w.g(100, "AcDbBlockBegin");
        w.g(2, name);
        w.g(70, 0);
        w.g(10, "0.0");
        w.g(20, "0.0");
        w.g(30, "0.0");
        w.g(3, name);
        w.g(1, "");
        w.g(0, "ENDBLK");
        w.g(5, eh);
        w.g(330, owner);
        w.g(100, "AcDbEntity");
        if ps {
            w.g(67, 1);
        }
        w.g(8, "0");
        w.g(100, "AcDbBlockEnd");
    }
    w.g(0, "ENDSEC");

    // ENTITIES
    w.g(0, "SECTION");
    w.g(2, "ENTITIES");
    for e in &ents {
        match e {
            Ent::Poly { layer, pts, closed } => {
                let hd = w.h();
                if pts.len() == 2 && !closed {
                    w.g(0, "LINE");
                    w.g(5, hd);
                    w.g(330, MS_BR);
                    w.g(100, "AcDbEntity");
                    w.g(8, layer);
                    w.g(100, "AcDbLine");
                    w.g(10, n(pts[0].0));
                    w.g(20, n(pts[0].1));
                    w.g(30, "0.0");
                    w.g(11, n(pts[1].0));
                    w.g(21, n(pts[1].1));
                    w.g(31, "0.0");
                    continue;
                }
                w.g(0, "LWPOLYLINE");
                w.g(5, hd);
                w.g(330, MS_BR);
                w.g(100, "AcDbEntity");
                w.g(8, layer);
                w.g(100, "AcDbPolyline");
                w.g(90, pts.len());
                w.g(70, if *closed { 1 } else { 0 });
                w.g(43, "0.0");
                for &(x, y) in pts {
                    w.g(10, n(x));
                    w.g(20, n(y));
                }
            }
            Ent::Spline { layer, cps, nseg } => {
                // Piecewise cubic Bézier as a clamped B-spline with triple interior knots.
                let mut k = vec![0.0; 4];
                for s in 1..*nseg {
                    k.extend([s as f64; 3]);
                }
                k.extend([*nseg as f64; 4]);
                let hd = w.h();
                w.g(0, "SPLINE");
                w.g(5, hd);
                w.g(330, MS_BR);
                w.g(100, "AcDbEntity");
                w.g(8, layer);
                w.g(100, "AcDbSpline");
                w.g(210, "0.0");
                w.g(220, "0.0");
                w.g(230, "1.0");
                w.g(70, 8);
                w.g(71, 3);
                w.g(72, k.len());
                w.g(73, cps.len());
                w.g(74, 0);
                w.g(42, "0.0000001");
                w.g(43, "0.0000001");
                for kv in k {
                    w.g(40, n(kv));
                }
                for &(x, y) in cps {
                    w.g(10, n(x));
                    w.g(20, n(y));
                    w.g(30, "0.0");
                }
            }
        }
    }
    w.g(0, "ENDSEC");

    // OBJECTS
    w.g(0, "SECTION");
    w.g(2, "OBJECTS");
    w.g(0, "DICTIONARY");
    w.g(5, ROOT_DICT);
    w.g(330, "0");
    w.g(100, "AcDbDictionary");
    w.g(281, 1);
    w.g(3, "ACAD_GROUP");
    w.g(350, GROUP_DICT);
    w.g(0, "DICTIONARY");
    w.g(5, GROUP_DICT);
    w.g(330, ROOT_DICT);
    w.g(100, "AcDbDictionary");
    w.g(281, 1);
    w.g(0, "ENDSEC");
    w.g(0, "EOF");

    let seed = w.h();
    Ok(w.out.replacen("__HANDSEED__", &seed, 1).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal DXF reader: (code, value) pairs.
    fn pairs(dxf: &str) -> Vec<(i32, String)> {
        let lines: Vec<&str> = dxf.split("\r\n").collect();
        assert!(lines.len() % 2 == 1 && lines.last() == Some(&""), "CRLF pairs");
        lines.chunks_exact(2).map(|c| (c[0].trim().parse::<i32>().expect("group code"), c[1].to_string())).collect()
    }

    fn entities(p: &[(i32, String)]) -> Vec<(String, String)> {
        // (type, layer) of each entity in the ENTITIES section
        let start = p.iter().position(|(c, v)| *c == 2 && v == "ENTITIES").unwrap();
        let mut out: Vec<(String, String)> = Vec::new();
        for (c, v) in &p[start + 1..] {
            if *c == 0 && v == "ENDSEC" {
                break;
            }
            if *c == 0 {
                out.push((v.clone(), String::new()));
            } else if *c == 8 {
                out.last_mut().unwrap().1 = v.clone();
            }
        }
        out
    }

    const SVG: &str = r#"<?xml version="1.0" ?>
<svg xmlns="http://www.w3.org/2000/svg" height="100.0" viewBox="0 0 200.0 100.0" width="200.0"><g id="subject-outline"><path d="M 10,10 L 190,10 L 190,90 L 10,90 Z" fill="white" fill-rule="evenodd" stroke="black" stroke-width="4"/></g>
	<defs><path d="M 0,0 L 1,1"/></defs>
	<!-- <path d="M 0,0 L 5,5"/> -->
	<path d="M 20,20 L 40,20" fill="none" stroke="black" stroke-width="1.2"/>
	<path d="M 20,30 C 30,40 40,40 50,30 C 60,20 70,20 80,30 L 90,30 L 95,35" fill="none"/>
	<g id="mask-layer"><polygon points="1,1 5,1 5,5"/></g>
	<path d="m 100,50 a 20,20 0 1 0 40,0 a 20,20 0 1 0 -40,0 z"/>
</svg>
"#;

    #[test]
    fn dxf_parses_with_expected_entities() {
        let dxf = String::from_utf8(svg_to_dxf(SVG).unwrap()).unwrap();
        let p = pairs(&dxf);
        assert_eq!(p.first().unwrap(), &(0, "SECTION".to_string()));
        assert_eq!(p.last().unwrap(), &(0, "EOF".to_string()));
        assert!(p.iter().any(|(c, v)| *c == 1 && v == "AC1015"));
        // layers
        for l in ["LINES", "CUTOUT_OUTLINE", "MASK"] {
            assert!(p.iter().any(|(c, v)| *c == 2 && v == l), "layer {l}");
        }
        let ents = entities(&p);
        let count = |t: &str, l: &str| ents.iter().filter(|(a, b)| a == t && b == l).count();
        assert_eq!(count("LWPOLYLINE", "CUTOUT_OUTLINE"), 1);
        assert_eq!(count("LINE", "LINES"), 1);
        assert_eq!(count("SPLINE", "LINES"), 2, "{ents:?}"); // bezier run + circle arcs
        assert_eq!(count("LWPOLYLINE", "LINES"), 1);
        assert_eq!(count("LWPOLYLINE", "MASK"), 1);
        assert_eq!(ents.len(), 6, "defs and comments are skipped: {ents:?}");
        // the 2-segment spline: 7 control points, 4+3+4 = 11 knots
        let i = p.iter().position(|(c, v)| *c == 0 && v == "SPLINE").unwrap();
        let knots = p[i..].iter().find(|(c, _)| *c == 72).unwrap().1.parse::<usize>().unwrap();
        let cps = p[i..].iter().find(|(c, _)| *c == 73).unwrap().1.parse::<usize>().unwrap();
        assert_eq!((knots, cps), (11, 7));
        // Y flip: the outline top edge (svg y=10) becomes y=90
        let j = p.iter().position(|(c, v)| *c == 0 && v == "LWPOLYLINE").unwrap();
        assert_eq!(p[j..].iter().find(|(c, _)| *c == 20).unwrap().1, "90.0");
        // handles are unique
        let mut hs: Vec<&String> = p.iter().filter(|(c, _)| *c == 5).map(|(_, v)| v).collect();
        let total = hs.len();
        hs.sort();
        hs.dedup();
        assert_eq!(hs.len(), total);
    }

    #[test]
    fn arc_endpoints_are_exact() {
        let s = parse_path("M 0,0 A 10 10 0 0 1 20,0");
        assert_eq!(s.len(), 1);
        let last = s[0].segs.last().unwrap();
        if let PSeg::C(_, _, _, p) = last {
            assert!((p.0 - 20.0).abs() < 1e-9 && p.1.abs() < 1e-9);
        } else {
            panic!()
        }
        // midpoint of a semicircle bulges by the radius
        if let PSeg::C(_, _, _, p) = s[0].segs[0] {
            assert!((p.1.abs() - 10.0).abs() < 1e-6, "{p:?}");
        }
    }

    #[test]
    fn path_tokens() {
        let s = parse_path("M1-2l3.5.5e1h-1v2Q 0 0 1 1t2 2s1 1 2 2z");
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        assert_eq!(s[0].segs[0], PSeg::L((1.0, -2.0), (4.5, 3.0)));
    }

    #[test]
    fn rejects_non_svg() {
        assert!(svg_to_dxf("hello").is_err());
    }
}
