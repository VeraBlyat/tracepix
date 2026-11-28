#![windows_subsystem = "windows"]
//! TracePix: turn a photo into a clean CAD line drawing, locally.

mod app;
mod job;
#[cfg(feature = "mock")]
mod mock;
mod photo;
mod theme;
mod tpx;

use std::borrow::Cow;

use gpui_kit::*;

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        ImageUp,
        ImagePlus,
        Download,
        WandSparkles,
        Dices,
        FileBraces,
        ShieldCheck,
        ChevronsLeftRight,
        X,
        CircleQuestionMark,
        SlidersHorizontal,
        Timer,
        RotateCcw
    ]
);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

fn main() {
    gpui_kit::application().with_assets(AppAssets).run(|cx: &mut App| {
        gpui_kit::init(cx);
        theme::install(None, cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("TracePix".into()), ..Default::default() }),
            window_min_size: Some(size(px(900.), px(620.))),
            app_id: Some("TracePix".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| app::TracePix::new(window, cx)))
            .expect("open TracePix window");
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
