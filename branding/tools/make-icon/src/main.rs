//! Rasterises branding/tracepix-mark.svg with resvg and packs a multi-size
//! Windows icon (16/24/32/48/64/128/256) plus PNG exports.
//!
//! Usage: cargo run --release -- <mark.svg> <out_dir>

use std::{env, fs, path::PathBuf};

use resvg::{tiny_skia, usvg};

fn render(tree: &usvg::Tree, size: u32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("pixmap");
    let s = tree.size();
    let scale = size as f32 / s.width().max(s.height());
    resvg::render(tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap
}

/// tiny-skia stores premultiplied RGBA; ICO/PNG want straight alpha.
fn demultiply(p: &tiny_skia::Pixmap) -> Vec<u8> {
    p.pixels()
        .iter()
        .flat_map(|c| {
            let c = c.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

fn main() {
    let mut args = env::args().skip(1);
    let svg = PathBuf::from(args.next().unwrap_or_else(|| "../../tracepix-mark.svg".into()));
    let out = PathBuf::from(args.next().unwrap_or_else(|| "../..".into()));
    fs::create_dir_all(&out).unwrap();

    let data = fs::read(&svg).expect("read svg");
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).expect("parse svg");

    let mut dir = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16u32, 24, 32, 48, 64, 128, 256] {
        let px = render(&tree, size);
        let img = ico::IconImage::from_rgba_data(size, size, demultiply(&px));
        dir.add_entry(ico::IconDirEntry::encode(&img).expect("encode"));
        if matches!(size, 32 | 256) {
            px.save_png(out.join(format!("tracepix-{size}.png"))).unwrap();
        }
    }
    let px = render(&tree, 512);
    px.save_png(out.join("tracepix-512.png")).unwrap();

    let f = fs::File::create(out.join("tracepix.ico")).unwrap();
    dir.write(f).unwrap();
    println!("wrote {}", out.join("tracepix.ico").display());
}
