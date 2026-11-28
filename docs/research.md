# TracePix: technical research (verified 2026-11-26)

Every version, size and URL below was checked on crates.io, GitHub or Hugging Face on 2026-11-26. Zip contents were read from the archives' central directories with HTTP range requests, so nothing large was downloaded.

## 0. Verdict on the planned architecture

The plan holds, with these corrections:

| Planned | Correction |
|---|---|
| Upstream `gpui` from crates.io, or a git dependency on zed | crates.io `gpui` is stuck at **0.2.2 (2025-10-22)** and is too old to use. Use **`gpui-kit = "=0.11.0"`** (longbridge). It pins **`gpui-pre =0.3.14`**, a crates.io snapshot of `zed@f126950f9d3b62666f97437ae5d4ccac2272c4db` that includes `gpui_platform`. It has Windows CI, and gpui-component comes in the same package, so you need no git dependency. |
| Executable `sd.exe` | The CLI is now **`sd-cli.exe`**, with `sd-server.exe` alongside it. The old flags still work. The project now pushes its DGL script language (`-M dgl`), but the CLI section is still documented and maintained. |
| `--clip-on-cpu`, `--control-net-cpu` | These still parse but print a deprecation notice. Use **`--backend te=cpu,controlnet=cpu`** instead. |
| ControlNet "lineart" annotator taken straight from Informative Drawings output | The ControlNet preprocessor **inverts** the output. The lineart ControlNet expects **white lines on a black background**, whereas Informative Drawings outputs black on white. |
| Ship onnxruntime.dll next to the exe | The default `ort` setup (`download-binaries`) **links ONNX Runtime statically** on Windows, so no DLL is needed. |

---

## 1. GPUI

### Choosing a dependency (best option for Windows today)

| Option | Status |
|---|---|
| `gpui` on crates.io | 0.2.2, released 2025-10-22. Older versions are yanked. Stale: it predates the `gpui` / `gpui_platform` split. **Avoid.** |
| git dependency on zed-industries/zed | Works, but it pulls in the whole Zed workspace. Zed builds with Rust **1.100.0** (see `rust-toolchain.toml`). |
| **`gpui-pre` = 0.3.14** (2026-11-23), plus `gpui-pre-platform`, `gpui-pre-macros`, etc. | Published by Jason Lee (huacnlee, the gpui-component maintainer). Apache-2.0 snapshot of zed@f126950. The lib names are `gpui` and `gpui_platform`. |
| **`gpui-kit` = 0.11.0** (2026-11-23) | **Recommended.** A single dependency that re-exports `gpui::*`, `gpui_platform` (as `platform`), `gpui_base` (`base`), `gpui_component` (`component`) and the Lucide assets. It pins `gpui-pre =0.3.14`. CI covers `windows-latest`. Repo: https://github.com/longbridge/gpui-kit (formerly longbridge/gpui-component). Docs: https://gpui-kit.com |

Pin exactly (`=0.11.0`) because releases come out weekly and break things. The matching `gpui-component` is 0.11.0, which `gpui-kit` brings in through its default `component` feature. If you ever depend on `gpui-component` directly, alias gpui as `gpui = { package = "gpui-pre", version = "=0.3.14" }` and `gpui_platform = { package = "gpui-pre-platform", version = "=0.3.14" }`. Never mix it with crates.io `gpui` 0.2.2.

### Windows build prerequisites
- Latest stable Rust; Zed uses 1.100.0. Target `x86_64-pc-windows-msvc`.
- Visual Studio 2022/2026 or Build Tools with "Desktop development with C++" (MSVC x64/x86 build tools).
- **Windows SDK ≥ 10.0.20348.0.** Zed's component list uses `Windows11SDK.26100`. Two reasons:
  - **Release builds** compile HLSL shaders with **`fxc.exe`**, which is looked up in the newest installed Windows SDK; you can override it with the `GPUI_FXC_PATH` env var. Debug builds compile the shaders at runtime.
  - The `windows-manifest` feature embeds a manifest with `embed-resource`, which needs `rc.exe` from the SDK. If TracePix embeds its own manifest or icon resource, check for a conflict.
- CMake is **not** needed for GPUI itself; Zed only needs it for wasmtime. The Spectre-mitigated libs are also a Zed-only requirement.
- `gpui_platform` needs no features on Windows: windowing is Win32, text is DirectWrite, and rendering is DirectX 11.

### Cargo.toml
```toml
[package]
name = "tracepix"
version = "0.1.0"
edition = "2024"

[dependencies]
gpui-kit = "=0.11.0"          # re-exports gpui (gpui-pre 0.3.14) + gpui-component 0.11
anyhow = "1"
smol = "2"                    # optional, for process I/O in background tasks
ort = "=2.0.0-rc.15"
image = "0.25"
```
(`gpui-kit` default features are `component`, `assets` and `x11`. The x11 feature is harmless on Windows.)

### main.rs: one window with an image, an Open button, a Save dialog, file drag and drop, and a background job

This sketch is written against the verified API signatures but has **not been compiled**. Expect small fixes, such as missing imports.

```rust
use std::path::PathBuf;
use std::sync::Arc;
use gpui_kit::*;                               // gpui::* re-exported
use gpui_kit::component::button::*;

struct TracePix {
    preview: Option<Arc<Image>>,               // bytes-based image (avoids path cache staleness)
    status: SharedString,
}

impl TracePix {
    fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.status = "Processing…".into();
        cx.notify();
        // Heavy work off the UI thread, then hop back to update the entity.
        cx.spawn(async move |this, cx| {
            let bytes = cx
                .background_spawn(async move { std::fs::read(&path) })   // AppContext::background_spawn
                .await;
            this.update(cx, |this, cx| {
                match bytes {
                    Ok(b) => {
                        this.preview = Some(Arc::new(Image::from_bytes(ImageFormat::Png, b)));
                        this.status = "Done".into();
                    }
                    Err(e) => this.status = format!("Error: {e}").into(),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_dialog(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true, directories: false, multiple: false,
            prompt: Some("Open photo".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = rx.await {
                if let Some(p) = paths.pop() {
                    this.update(cx, |this, cx| this.load(p, cx)).ok();
                }
            }
        })
        .detach();
    }

    fn save_dialog(&mut self, cx: &mut Context<Self>) {
        let dir = std::env::current_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some("drawing.svg"));
        cx.spawn(async move |_this, _cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = std::fs::write(path, b"<svg/>");
            }
        })
        .detach();
    }
}

impl Render for TracePix {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("root")
            .size_full().flex().flex_col().gap_2().p_4()
            .bg(rgb(0xffffff)).text_color(rgb(0x111111))
            // external file drag & drop
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(0xeef4ff)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _w, cx| {
                if let Some(p) = paths.paths().first() { this.load(p.clone(), cx); }
            }))
            .child(
                div().flex().gap_2()
                    .child(Button::new("open").primary().label("Open…")
                        .on_click(cx.listener(|this, _, _w, cx| this.open_dialog(cx))))
                    .child(Button::new("save").label("Save SVG…")
                        .on_click(cx.listener(|this, _, _w, cx| this.save_dialog(cx)))),
            )
            .child(self.status.clone())
            .children(self.preview.clone().map(|img_data| {
                img(img_data).w_full().flex_1().object_fit(ObjectFit::Contain)
            }))
            // plain-GPUI clickable div alternative (needs .id()):
            // div().id("btn").on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| { ... }))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);                          // required before using components
            let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
            gpui_kit::open_window(
                WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
                cx,
                |_, cx| cx.new(|_| TracePix { preview: None, status: "Drop a photo".into() }),
            )
            .expect("open window");
            cx.activate(true);
        });
}
```
How these calls are defined on zed main / the gpui-pre 0.3.14 snapshot:
- `App::prompt_for_paths(PathPromptOptions{files,directories,multiple,prompt}) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>>`.
- `prompt_for_new_path(&Path, Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>>`.
- `Context::spawn(async move |weak: WeakEntity<T>, cx: &mut AsyncApp| ...)`, then `WeakEntity::update(cx, |this, cx| ..) -> Result<R>`.
- `background_spawn` / `background_executor().spawn(...)` for `Send` futures.
- `ExternalPaths(pub SmallVec<[PathBuf;2]>)` with `.paths()`.
- `img(src)` accepts `PathBuf`, `&Path`, `SharedString` URIs, `Arc<Image>` (`Image::from_bytes(ImageFormat, Vec<u8>)`) and `Arc<RenderImage>`.

Use `Arc<Image>` or `RenderImage` for generated results. `img(PathBuf)` caches by path, so if the file is rewritten under the same name, the display can stay stale.

Raw GPUI without the kit: depend on `gpui = { package = "gpui-pre", version = "=0.3.14" }` and `gpui_platform = { package = "gpui-pre-platform", version = "=0.3.14" }`, call `gpui_platform::application().run(..)` then `cx.open_window(..)`, and implement `Render` the same way. The reference examples are `crates/gpui/examples/hello_world.rs`, `drag_drop.rs` and `image_loading.rs` in zed.

---

## 2. stable-diffusion.cpp (leejet/stable-diffusion.cpp)

**Latest release:** `master-1133-52491bd`, published 2026-11-25. Every master build is published as a rolling release, so pin this tag. https://github.com/leejet/stable-diffusion.cpp/releases/tag/master-1133-52491bd

| Asset | Size (bytes) | URL |
|---|---|---|
| `sd-master-52491bd-bin-win-cuda12-x64.zip` | 413,198,691 | https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1133-52491bd/sd-master-52491bd-bin-win-cuda12-x64.zip |
| `cudart-sd-bin-win-cu12-x64.zip` | 563,452,046 | https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1133-52491bd/cudart-sd-bin-win-cu12-x64.zip |
| (Vulkan fallback) `sd-master-52491bd-bin-win-vulkan-x64.zip` | 31,077,895 | https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1133-52491bd/sd-master-52491bd-bin-win-vulkan-x64.zip |

**Contents of the CUDA zip** (uncompressed sizes):
- `sd-cli.exe` (0.58 MB), `sd-server.exe`.
- `stable-diffusion.dll` (117.6 MB), `ggml-cuda.dll` (382.6 MB), `ggml.dll`, `ggml-base.dll`.
- `ggml-cpu-{x64,sse42,sandybridge,haswell,skylakex,icelake,cascadelake,cannonlake,alderlake}.dll`.
- `libwebp*.dll`, `libsharpyuv.dll`, `webm.dll`.
- License files `ggml.txt`, `stable-diffusion.cpp.txt` and `cutlass.txt`.

**Contents of the cudart zip:**
- `cudart64_12.dll` (0.57 MB)
- `cublas64_12.dll` (113.7 MB)
- `cublasLt64_12.dll` (674.7 MB)

The whole CUDA sidecar is about **1.3 GB** on disk. All of these files go in one folder next to `sd-cli.exe`.

**Driver compatibility:** the build uses the **CUDA 12.8.1** toolkit with `CMAKE_CUDA_ARCHITECTURES=61;70;75;80;86;89;90;100;120`. Both target GPUs are covered: **sm_75** (RTX 2060) and **sm_89** (RTX 4050). CUDA 12.8 needs Windows driver ≥ 570.x (≥ 528.33 with minor-version compatibility), so **driver 617.42 is fine**.

To ship a much smaller sidecar, build it yourself with `-DSD_CUDA=ON -DCMAKE_CUDA_ARCHITECTURES="75;89"` instead of the fat binary.

**Note:** issue #2379 (open, 2026-11-18) reports that **Windows 11 Smart App Control blocks the unsigned DLLs** of the release build; the report is for the Vulkan build. Plan to code-sign the bundled DLLs, or document the workaround.

### Model loading
- `-m` takes a single-file SD1.x checkpoint in `.safetensors`, `.ckpt` or `.gguf`. The docs use `v1-5-pruned-emaonly.safetensors` directly, and fp16 single-file safetensors also load.
- `--control-net` takes a ControlNet `.safetensors`; the bundled SD 1.5 ControlNet recipe loads `control_*-fp16.safetensors` files.
- `--control-type` is only needed for SDXL Union models; leave it out for SD1.5.
- `-M convert` can pre-quantize weights (for example q8_0) to save VRAM, but this is optional.

### Exact flags in `examples/common/common.cpp` and `examples/cli/main.cpp` at master
| Purpose | Flag |
|---|---|
| mode | `-M img_gen` (the default; also `vid_gen`, `convert`, `upscale`, `metadata`, `dgl`) |
| model | `-m, --model PATH`; separate VAE with `--vae PATH` |
| ControlNet | `--control-net PATH`, `--control-image PATH`, `--control-strength F` (default 0.9) |
| prompts | `-p, --prompt`, `-n, --negative-prompt` |
| img2img | `-i, --init-img PATH`, `--strength F` (default 0.75) |
| size | `-W, --width`, `-H, --height` (SD1.5: multiples of 64) |
| sampling | `--steps N` (default 20), `--cfg-scale F` (default 7.0), `--sampling-method {euler, euler_a, heun, dpm2, dpm++2s_a, dpm++2m, dpm++2mv2, ipndm, ipndm_v, lcm, ddim_trailing, tcd, …}`, `--scheduler {discrete, karras, exponential, ays, gits, sgm_uniform, simple, …}` |
| seed | `-s, --seed N` (the CLI defaults to **42**; `-1` means random) |
| output | `-o, --output PATH` (default `./output.png`) |
| memory | `--vae-tiling`, `--vae-tile-size`, `--offload-to-cpu`, `--backend te=cpu,controlnet=cpu,vae=cpu` (the deprecated aliases `--clip-on-cpu`, `--control-net-cpu`, `--vae-on-cpu` still parse), `--flash-attn on/off/auto` (default auto) |
| logging | `--log-level debug/verbose/info/warn/error`, `-v`; `--disable-image-metadata` |

**Progress output format.** Step progress goes to **stdout** using `\r` with no newline until the last step (`util.cpp: print_progress_line`):
```
\r|==========>                    | 7/25 - 1.85it/s - ETA 00:09\x1b[K      (ends with \n at step==steps)
```
- The speed is shown as `%.2fit/s`, or `%.2fs/it` when slower than 1 it/s.
- `ETA mm:ss` is shown only if the total is expected to exceed 15 s.
- Weight loading prints a similar bar, but its speed field ends in `MB/s` or `GB/s` and the bar uses `#` instead of `=`.

To parse it, split stdout on `\r` and `\n`, strip ANSI codes, and match `(\d+)/(\d+) - +[\d.]+(it/s|s/it)`. Treat a match ending in `MB/s` or `GB/s` as model loading. Logs go to stderr. Run the process with `CREATE_NO_WINDOW` and read both pipes.

**Control image:** there is no built-in lineart preprocessor; only canny exists, via DGL. Supply the preprocessed control PNG yourself, **resized to exactly W×H**. The docs contradict each other on whether `--image-preprocess` still exists (the CLI README mentions it, the image-preprocessing guide says it was removed), so do the resizing in Rust.

**Known ControlNet issues:** no open SD1.5 ControlNet bug was found. Recent closed PRs include ControlNet output caching (#1655), hot-reload (#1768), SDXL fixes (#1752) and SDXL Union (#2284). Older resolved issues involved high-resolution control images (#642) and context memory with ControlNet (#178). If you see black or NaN images, try `--linear-scale 0.0078125 --attn-scale 0.0078125` (from `docs/troubleshooting.md`).

### sd-cli command template (txt2img + ControlNet lineart, 6 GB VRAM)
```
sd-cli.exe -M img_gen ^
  -m "models\v1-5-pruned-emaonly-fp16.safetensors" ^
  --control-net "models\control_v11p_sd15_lineart_fp16.safetensors" ^
  --control-image "work\control.png" --control-strength 1.0 ^
  -p "{POSITIVE}" -n "{NEGATIVE}" ^
  -W 512 -H 512 --steps 25 --cfg-scale 7 ^
  --sampling-method dpm++2m --scheduler karras ^
  -s {SEED} --vae-tiling -o "work\gen.png"
```
- **img2img variant:** add `-i "work\init.png" --strength 0.6`, where `init.png` is the annotator line art as black-on-white RGB.
- **If VRAM runs out:** add `--backend te=cpu,controlnet=cpu` (the equivalent of `--clip-on-cpu --control-net-cpu`).

---

## 3. Model files

| Model | File / direct URL | Size (bytes) | Licence |
|---|---|---|---|
| SD 1.5 fp16 (single file) | https://huggingface.co/Comfy-Org/stable-diffusion-1.5/resolve/main/v1-5-pruned-emaonly-fp16.safetensors | 2,132,696,762 | CreativeML OpenRAIL-M |
| (official fp32 alternative) | https://huggingface.co/stable-diffusion-v1-5/stable-diffusion-v1-5/resolve/main/v1-5-pruned-emaonly.safetensors | 4,265,146,304 | CreativeML OpenRAIL-M |
| ControlNet v1.1 lineart fp16 | https://huggingface.co/comfyanonymous/ControlNet-v1-1_fp16_safetensors/resolve/main/control_v11p_sd15_lineart_fp16.safetensors | 722,601,100 | OpenRAIL (lllyasviel/ControlNet-v1-1) |
| (smaller ControlNet: Control-LoRA rank 128) | …/control_lora_rank128_v11p_sd15_lineart_fp16.safetensors | 135,722,816 | same. sd.cpp support for the control-LoRA format is **unverified**, so use the full model. |
| Lineart annotator ONNX, exact port of the ControlNet `sk_model.pth` | https://huggingface.co/Buuta/controlnet_aux_onnx/resolve/main/lineart.onnx (coarse: `lineart_coarse.onnx`, same size) | 17,178,141 | MIT weights (Informative Drawings); Apache-2.0 wrapper |
| Lineart annotator ONNX, documented alternative | https://huggingface.co/ipsilondev/informative-drawings-onnx/resolve/main/contour.onnx (fp16 weights). Also `contour_fp32.onnx` (17,185,981), `anime.onnx`, `opensketch.onnx` | 8,602,686 | MIT |
| IS-Net general-use | https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx | 178,648,008 | Apache-2.0 (xuebinqin/DIS); rembg is MIT |

The official stable-diffusion-v1-5 repo has **no** fp16 single file, which is why the Comfy-Org mirror (564k downloads) is listed. Another option is `genai-archive/stable-diffusion-v1-5` `v1-5-pruned-emaonly.fp16.safetensors` (2,132,650,708 bytes).

**Fine-tune advice:** every SD1.5 fine-tune inherits CreativeML OpenRAIL-M, so no truly "permissive" one exists. The popular general fine-tunes (for example `Lykon/dreamshaper-8`, OpenRAIL-M) are not known to give cleaner technical line art than base SD1.5 under ControlNet lineart. In this pipeline the ControlNet and the prompt dominate. **Keep base SD1.5 as the default** and allow the user to swap in a different checkpoint.

### Lineart annotator I/O
**Buuta `lineart.onnx`** (torch 2.15 dynamo export of controlnet_aux `LineartDetector`; the pre- and post-processing is built into the graph):
- Input `image`: **uint8 `[N,H,W,3]`, BGR**, 0–255, dynamic H and W (use multiples of 8). The graph flips to RGB and divides by 255.
- Output `output`: **float32 `[N,3,H,W]`, RGB 0..1, already inverted** (white lines on black), ready for ControlNet.
- The repo is new (2026-11-18, few downloads). Validate it once against expected output: the mean should be dark, with bright lines.

**ipsilondev `contour.onnx`** (Informative Drawings `Generator(3,1,3)`, opset 17):
- Input `image`: float32 `[1,3,H,W]`, RGB, **0..1 (pixel/255), no mean or std**, dynamic H and W.
- Output `lines`: float32 `[1,1,H,W]`, 0..1, **black lines on white**.
- For ControlNet, compute `control = 255 − lines·255`. That matches controlnet_aux exactly, which takes `/255` in, runs the model, then does `255 − x`.
- Use the uninverted map (black on white) as the img2img init or as a direct tracing source.
- InstanceNorm makes the output depend on image size, so feed the whole image at the target resolution (512–1024), not tiles.

**Fallback if neither works:** export `lllyasviel/Annotators/sk_model.pth` (17,173,511 bytes; `sk_model2.pth` is the coarse one) yourself with `torch.onnx.export(Generator(3,1,3))`, using the controlnet_aux `lineart/__init__.py` model code. Otherwise, use Canny edges computed in Rust.

### IS-Net (rembg `isnet-general-use`)
- Input `input_image`: float32 `[1,3,1024,1024]` RGB. Resize with Lanczos to 1024×1024, divide by the image max (in practice /255), then compute `(x − 0.5) / 1.0`.
- Outputs: the first output is `output_image`, `[1,1,1024,1024]`. The other outputs are side outputs; use only `outputs[0]`.
- Postprocess as rembg does: `pred = (pred − min)/(max − min)`, scale to 0–255, then resize back to the original size with Lanczos.

---

## 4. `ort` crate
- **Current version: `2.0.0-rc.15`** (2026-10-19). There is no stable 2.x; all 1.x versions are yanked. It needs Rust 1.92 or later and is licensed MIT/Apache-2.0. It bundles **ONNX Runtime 1.31.0** (opset ≤ 24). Pin it exactly: `ort = "=2.0.0-rc.15"`.
- Default features: `std, ndarray, tracing, download-binaries, tls-native, copy-dylibs, api-31`.
- **`download-binaries`** (the default) downloads pyke's **statically linked** ONNX Runtime build at build time. The archive is attested and listed in `ort-sys/build/download/dist.tsv`. The **result is one exe with no onnxruntime.dll to ship.**
  - Windows builds include the DirectML EP. TracePix only needs the CPU EP.
  - The binaries need an **x86-64-v3** CPU (Haswell or later, any Ryzen), which every RTX-laptop CPU meets.
  - `copy-dylibs` only copies dylibs for EPs that need them, such as CUDA.
- **`load-dynamic`** is the alternative: `ort = { version = "=2.0.0-rc.15", default-features = false, features = ["std","ndarray","load-dynamic","api-31"] }`. Then call `let env = ort::init_from(dll_path)?.build()?;` before any other `ort` use, and create sessions with `Session::builder(&env)` (as the current ort linking docs show). Alternatively, set `ORT_DYLIB_PATH`, which is resolved relative to the exe. In that case, ship **`onnxruntime.dll`** (official Microsoft ORT 1.31 Windows x64 release) next to the exe.
- Recommendation: use the defaults (static link). Watch for an exe-size increase of about 20–30 MB.

---

## 5. Prompt and settings for clean B/W technical line drawings (SD1.5 + ControlNet lineart)

These are starting points from community practice and my own reasoning, not from an official source. Tune them on real photos.

- **Mode:** use **txt2img with the lineart control image**. This is the standard ControlNet use, and the photo's colours and shading do not leak into the result.
  - Optional "clean-up" mode: run **img2img with `init = annotator lines as black-on-white`**, `--strength 0.55–0.7`, plus the same ControlNet. This strongly enforces the white background and is useful when txt2img adds texture.
  - Do **not** use the photo itself as the img2img init.
- **Positive prompt:** `clean technical line drawing of {subject}, black ink outlines on pure white background, thin uniform line weight, vector line art, CAD drawing, blueprint style, minimal, no shading, high contrast, monochrome`
- **Negative prompt:** `color, colorful, shading, shadow, gradient, gray, hatching, cross-hatching, texture, noise, photo, photorealistic, 3d render, painting, sketchy, rough, messy lines, double lines, thick lines, blurry, background, frame, border, text, watermark, signature, lowres, jpeg artifacts`
- **Control strength:** 1.0. Use 0.8–0.9 if lines come out too literal or noisy, and 1.1–1.2 to force fidelity to the geometry.
- **Steps:** 20–30; 25 is a good default.
- **CFG scale:** 6–8; 7 is a good default. Higher values increase contrast but also add artefacts.
- **Sampler:** `dpm++2m` with `--scheduler karras`, or `euler` / `discrete` as a deterministic alternative. Avoid ancestral samplers (`euler_a`), because seeds stay less stable between preview and final.
- **Resolution on 6 GB:** 512×512 for previews and 768×768 for finals (or 768×512, 512×768; keep multiples of 64), with `--vae-tiling` at 768 and above.
  - Approximate fp16 memory: UNet ~1.7 GB, ControlNet ~0.7 GB, CLIP ~0.25 GB, VAE ~0.16 GB plus activations. This should fit at 768 on 6 GB; if it doesn't, move the text encoder and ControlNet to CPU with `--backend`.
  - Above 768, SD1.5 composition degrades. Instead, upscale the final raster or trace at 2× after thresholding.
- **Post-processing:** generated output is never perfectly binary. Use Otsu or adaptive thresholding, then morphological open/close, then skeletonize (Zhang-Suen), then prune spurs shorter than N px, then trace polylines, then simplify (RDP), then fit Béziers. It is worth comparing the result with tracing the annotator output directly; for photos of objects it is often already CAD-clean.
