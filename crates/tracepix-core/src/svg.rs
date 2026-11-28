//! SVG writer following the PixTrace conventions (see eval/reference-style.md):
//! a canvas of 2400 px on the long side, an optional `<g id="subject-outline">`
//! (white fill, evenodd, 4 px black stroke) first, then one `<path>` per stroke
//! with absolute M / L / C commands, `fill="none" stroke="black" stroke-width="1.2"`.
//! Line paths are never closed with `Z` (a loop simply ends at its start point).

use std::fmt::Write;

use crate::curves::{Path, Seg};

pub const CANVAS_LONG_SIDE: u32 = 2400;

#[derive(Clone, Copy, Debug)]
pub struct SvgStyle {
    pub stroke_width: f32,
    pub outline_width: f32,
}

impl Default for SvgStyle {
    fn default() -> Self {
        Self { stroke_width: 1.2, outline_width: 4.0 }
    }
}

/// Canvas size for a photo of `w` x `h`: 2400 px on the long side.
pub fn canvas_size(w: u32, h: u32) -> (u32, u32) {
    let s = CANVAS_LONG_SIDE as f64 / w.max(h).max(1) as f64;
    (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
}

/// Number with at most 2 decimals, no trailing zeros, no "-0".
pub fn fmt_num(v: f32) -> String {
    let r = (v as f64 * 100.0).round() / 100.0;
    let r = if r == 0.0 { 0.0 } else { r };
    let mut s = format!("{r:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

fn pt(out: &mut String, p: (f32, f32)) {
    let _ = write!(out, "{},{}", fmt_num(p.0), fmt_num(p.1));
}

/// Absolute M / L / C path data.
pub fn path_d(p: &Path) -> String {
    let mut d = String::from("M ");
    pt(&mut d, p.start);
    for s in &p.segs {
        match *s {
            Seg::Line(a) => {
                d.push_str(" L ");
                pt(&mut d, a);
            }
            Seg::Cubic(a, b, c) => {
                d.push_str(" C ");
                pt(&mut d, a);
                d.push(' ');
                pt(&mut d, b);
                d.push(' ');
                pt(&mut d, c);
            }
        }
    }
    if p.closed {
        d.push_str(" Z");
    }
    d
}

/// Full SVG document. `outline` subpaths form one evenodd path in the subject-outline group.
pub fn write_svg(width: u32, height: u32, outline: &[Path], lines: &[Path], style: &SvgStyle) -> String {
    let mut s = String::with_capacity(256 + lines.len() * 200);
    s.push_str("<?xml version=\"1.0\" ?>\n");
    let _ = write!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:ev=\"http://www.w3.org/2001/xml-events\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" baseProfile=\"full\" height=\"{h}.0\" version=\"1.1\" \
         viewBox=\"0 0 {w}.0 {h}.0\" width=\"{w}.0\">",
        w = width,
        h = height
    );
    if !outline.is_empty() {
        let d: Vec<String> = outline.iter().map(path_d).collect();
        let _ = write!(
            s,
            "<g id=\"subject-outline\"><path d=\"{}\" fill=\"white\" fill-rule=\"evenodd\" stroke=\"black\" stroke-width=\"{}\"/></g>",
            d.join(" "),
            fmt_num(style.outline_width)
        );
    }
    s.push_str("\n\t<defs/>\n");
    let sw = fmt_num(style.stroke_width);
    for p in lines {
        let _ = writeln!(
            s,
            "\t<path d=\"{}\" fill=\"none\" stroke=\"black\" stroke-width=\"{sw}\"/>",
            path_d(&Path { closed: false, ..p.clone() })
        );
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(fmt_num(12.0), "12");
        assert_eq!(fmt_num(12.345), "12.35");
        assert_eq!(fmt_num(-0.001), "0");
        assert_eq!(fmt_num(0.5), "0.5");
    }

    #[test]
    fn canvas() {
        assert_eq!(canvas_size(4000, 3000), (2400, 1800));
        assert_eq!(canvas_size(600, 1200), (1200, 2400));
    }

    #[test]
    fn document_structure() {
        let line = Path { start: (1.0, 2.0), segs: vec![Seg::Line((3.0, 4.0)), Seg::Cubic((5.0, 6.0), (7.0, 8.0), (9.5, 10.25))], closed: false };
        let outline = Path::polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)], true);
        let svg = write_svg(2400, 1800, &[outline], &[line.clone(), line], &SvgStyle::default());
        assert!(svg.starts_with("<?xml version=\"1.0\" ?>\n<svg "));
        assert!(svg.contains("viewBox=\"0 0 2400.0 1800.0\" width=\"2400.0\""));
        assert!(svg.contains("<g id=\"subject-outline\"><path d=\"M 0,0 L 10,0 L 10,10 Z\" fill=\"white\" fill-rule=\"evenodd\""));
        assert!(svg.contains("stroke-width=\"4\""));
        assert_eq!(svg.matches("<path d=\"M 1,2 L 3,4 C 5,6 7,8 9.5,10.25\" fill=\"none\" stroke=\"black\" stroke-width=\"1.2\"").count(), 2);
        assert!(svg.trim_end().ends_with("</svg>"));
        // outline comes before the defs and the line paths
        assert!(svg.find("subject-outline").unwrap() < svg.find("<defs/>").unwrap());
        // without outline there is no group
        let svg2 = write_svg(10, 10, &[], &[], &SvgStyle::default());
        assert!(!svg2.contains("<g"));
    }
}
