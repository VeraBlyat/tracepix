# TracePix brand

## Idea

TracePix turns pixels into vectors. The mark is **one continuous line**: it starts
as a staircase of square pixel steps (lower left), and resolves into a smooth cubic
Bezier that ends on a vector **anchor point** (upper right). The line shifts from cool
grey/white (raster) to Vermilion (vector) where the curve takes over.

## Files

| File | Use |
|---|---|
| `tracepix-mark.svg` | App mark (64×64, rounded graphite tile). Source of the icon. |
| `tracepix-logo.svg` | Mark + wordmark, horizontal lockup. |
| `tracepix.ico` | Windows icon: 16, 24, 32, 48, 64, 128, 256 px. Embedded in TracePix.exe. |
| `tracepix-{32,256,512}.png` | Raster exports of the mark. |
| `tools/make-icon` | Rust tool (resvg + ico) that regenerates the ICO and PNGs. |

Regenerate after editing the mark:

```
cd branding/tools/make-icon
cargo run --release -- ../../tracepix-mark.svg ../..
```

## Wordmark

"Trace" in Graphite + "Pix" in Vermilion, one word, no space, title case both halves.
Set in **Segoe UI Variable Display Semibold** (system font on Windows 11; falls back to
Segoe UI). Tracking slightly tight (-1.5%). Never stretch or recolour the halves
independently; on dark backgrounds "Trace" becomes Mist (#E9EBEF).

## Palette

| Token | Light | Dark | Use |
|---|---|---|---|
| Graphite (ink) | `#171A21` | `#E9EBEF` | Text, mark tile |
| Slate (muted) | `#5F6673` | `#9AA1AE` | Secondary text |
| Fog (subtle) | `#8C93A0` | `#6E7584` | Hints, captions |
| Mist (window) | `#F3F4F6` | `#0F1115` | Window background |
| Surface | `#FFFFFF` | `#171A21` | Cards, header |
| Board (stage) | `#EBEDF1` | `#12141A` | Canvas behind the photo, dotted |
| Rule (border) | `#DFE2E8` | `#2A2F3A` | Borders, dividers |
| **Vermilion (accent)** | `#FF5A36` | `#FF6A47` | Primary actions, progress, the vector half of the mark |
| Vermilion ink | `#C8401C` | `#FF8A6B` | Accent text/links (AA contrast) |
| Leaf (success) | `#1F9D6B` | `#2BB07D` | Done, local/offline badge |
| Amber (warning) | `#FFF6E0` / `#7A5200` | `#2E2614` / `#F0C46A` | Warning banner bg / text |
| Brick (danger) | `#D2333F` | `#E0464F` | Errors |

Drawings are always shown on white paper, in both themes.

## Type

- UI: the Windows system UI font (Segoe UI Variable via `.SystemUIFont`), 14 px base.
- Headings: same family, Semibold; section labels are 12 px uppercase Semibold in Fog.
- Technical details (paths, error output): Consolas / Cascadia Mono.

## Motion

While converting, a Vermilion **drafting scan line** sweeps down the photo over a fine
drafting grid with crop-mark corners; above the line the sheet is "inked" (lighter),
below it the photo waits. Capped at 30 fps; respects reduced-motion.

## In code

`crates/tracepix-app/src/theme.json` (gpui-component themes "TracePix Light/Dark") and
`crates/tracepix-app/src/theme.rs` (`Pal`, the extra brand tokens).
