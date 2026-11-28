<#
.SYNOPSIS
  Builds TracePix in release mode and assembles dist\TracePix\ (optionally zipped).

.DESCRIPTION
  dist\TracePix\
    TracePix.exe          desktop app (icon + version info embedded)
    tracepix-cli.exe      command-line converter
    runtime\sd\           stable-diffusion.cpp (sd-cli.exe + CUDA DLLs)
    runtime\models\       SD 1.5, ControlNet lineart, line-art annotator, IS-Net
    README.txt
    LICENSES.txt

  Runtime files are hard-linked from tracepix\runtime when dist is on the same volume
  (instant, no extra disk), otherwise copied. Use -Copy to force real copies.

.PARAMETER Zip         Also create dist\TracePix-<version>-win64.zip (several GB).
.PARAMETER Copy        Copy runtime files instead of hard-linking them.
.PARAMETER SkipBuild   Reuse existing release binaries.
.PARAMETER Models      Runtime model files to ship (default: those the core needs).
#>
[CmdletBinding()]
param(
    [switch]$Zip,
    [switch]$Copy,
    [switch]$SkipBuild,
    [string[]]$Models = @(
        'v1-5-pruned-emaonly-fp16.safetensors',
        'control_v11p_sd15_lineart_fp16.safetensors',
        'lineart.onnx',
        'contour.onnx',
        'isnet-general-use.onnx'
    )
)
$ErrorActionPreference = 'Stop'

$Root    = Split-Path -Parent $PSScriptRoot          # tracepix\
$Target  = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
$Release = Join-Path $Target 'release'
$Dist    = Join-Path $Root 'dist'
$Out     = Join-Path $Dist 'TracePix'
$RtSrc   = Join-Path $Root 'runtime'

function Step($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }

# --- toolchain -------------------------------------------------------------------
$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) { $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }
if (-not (Test-Path $cargo)) { throw "cargo not found; install Rust (rustup) first." }

if (-not $env:GPUI_FXC_PATH) {
    # gpui compiles its HLSL shaders with fxc.exe in release builds.
    $fxc = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\*\x64\fxc.exe' -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if ($fxc) { $env:GPUI_FXC_PATH = $fxc.FullName }
}

# --- build -----------------------------------------------------------------------
if (-not $SkipBuild) {
    Step 'cargo build --release (TracePix, tracepix-cli)'
    Push-Location $Root
    try {
        & $cargo build --release -p tracepix-app -p tracepix-cli
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
    } finally { Pop-Location }
}
foreach ($exe in 'TracePix.exe', 'tracepix-cli.exe') {
    if (-not (Test-Path (Join-Path $Release $exe))) { throw "missing $Release\$exe" }
}

# --- assemble ----------------------------------------------------------------------
Step "assembling $Out"
if (Test-Path $Out) { Remove-Item $Out -Recurse -Force }
New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item (Join-Path $Release 'TracePix.exe')     $Out
Copy-Item (Join-Path $Release 'tracepix-cli.exe') $Out

function Place-File([string]$src, [string]$dst) {
    New-Item -ItemType Directory -Force (Split-Path -Parent $dst) | Out-Null
    if (-not $Copy) {
        try { New-Item -ItemType HardLink -Path $dst -Target $src -ErrorAction Stop | Out-Null; return }
        catch { }   # different volume / FS: fall back to copy
    }
    Copy-Item $src $dst
}

if (-not (Test-Path (Join-Path $RtSrc 'sd\sd-cli.exe'))) {
    Write-Warning "runtime\sd\sd-cli.exe not found; the package will show TracePix's setup screen."
}
Step 'runtime\sd'
Get-ChildItem (Join-Path $RtSrc 'sd') -File -ErrorAction SilentlyContinue | ForEach-Object {
    Place-File $_.FullName (Join-Path $Out "runtime\sd\$($_.Name)")
}
Step 'runtime\models'
foreach ($m in $Models) {
    $src = Join-Path $RtSrc "models\$m"
    if (Test-Path $src) { Place-File $src (Join-Path $Out "runtime\models\$m") }
    else { Write-Warning "model not found: $m" }
}
if (Test-Path (Join-Path $RtSrc 'MANIFEST.md')) { Copy-Item (Join-Path $RtSrc 'MANIFEST.md') (Join-Path $Out 'runtime\MANIFEST.md') }

# --- docs --------------------------------------------------------------------------
$version = (Get-Item (Join-Path $Out 'TracePix.exe')).VersionInfo.ProductVersion
if (-not $version) { $version = '0.1.0' }

@"
TracePix $version
=================

Turn a photo into a clean CAD line drawing (SVG / DXF) with local generative AI.
Everything runs on this computer; no photo is ever uploaded.

REQUIREMENTS
  * Windows 10 or 11, 64-bit.
  * NVIDIA graphics card with at least 6 GB of video memory (VRAM), e.g. RTX 2060
    or newer, with a recent NVIDIA driver (CUDA 12 support, driver 525 or later).
    The CUDA runtime is included; you do not need to install the CUDA Toolkit.
  * 16 GB of system RAM recommended; about 5 GB of free disk space.

HOW TO USE
  1. Double-click TracePix.exe.
  2. Drop a photo (PNG, JPG or WebP) on the canvas, or click the canvas to browse.
     Objects, buildings and products with clear edges give the cleanest drawings.
  3. Choose the options on the right:
       Quality   Standard (best lines) or Draft (faster, slightly less refined).
       Detailed  more and finer lines; a little slower.
       Cutout    removes the background and draws only the main subject,
                 with an outline layer.
       Advanced  seed (random or fixed), control strength, steps, and loading a
                 tuning JSON file. "Reset" returns to the defaults.
  4. Press "Convert to drawing". The panel shows each stage, the step count,
     the estimated time left and the elapsed time; Cancel stops it at any point.
  5. Compare photo and drawing by dragging the divider, or switch on
     "Drawing only". Then use Save SVG (illustration tools) or Save DXF
     (AutoCAD R2000; layers LINES, CUTOUT_OUTLINE, MASK) to export.
     "Convert again (new seed)" makes a different variation of the same photo.
  Only one conversion runs at a time.

HOW LONG IT TAKES
  Measured on an RTX 2060 (6 GB) for a 1400 x 1400 photo with Cutout on:
    Standard  about 40 seconds
    Draft     about 35 seconds (the saving grows on larger images and with Detailed)
  The FIRST conversion after starting Windows (or after copying TracePix) can take
  1-2 minutes longer, while the 3 GB of AI models are read from disk. Other apps
  using the graphics card (games, video tools, other AI apps) also slow it down.

COMMAND LINE
  tracepix-cli.exe convert photo.jpg -o drawing.svg [--cutout] [--detailed] [--dxf]
  tracepix-cli.exe check        (verifies the runtime files)
  tracepix-cli.exe --help

FILES
  runtime\sd\       stable-diffusion.cpp engine (sd-cli.exe) and CUDA runtime
  runtime\models\   AI models (Stable Diffusion 1.5, ControlNet lineart,
                    line-art annotator, IS-Net background removal)
  Keep the runtime folder next to TracePix.exe. TRACEPIX_RUNTIME overrides it.

TROUBLESHOOTING
  "Finish setting up TracePix": the runtime folder is incomplete; extract the
    whole package again, keeping the folder structure.
  "Not enough memory to draw": close other GPU-heavy apps, turn off Detailed,
    or use Draft.
  Use "Show technical details" > "Copy details" on any error to report it.

Licences: see LICENSES.txt.
"@ | Set-Content -Encoding utf8 (Join-Path $Out 'README.txt')

@"
TracePix third-party licences
=============================

TracePix itself: MIT licence.

AI models (runtime\models)
--------------------------
* Stable Diffusion v1.5 (v1-5-pruned-emaonly-fp16.safetensors)
  CreativeML OpenRAIL-M licence. https://huggingface.co/spaces/CompVis/stable-diffusion-license
  The use-based restrictions of Attachment A of that licence apply to you as a user:
  you may not use the model or its outputs for the purposes listed there.
* ControlNet v1.1 lineart (control_v11p_sd15_lineart_fp16.safetensors)
  lllyasviel/ControlNet-v1-1, released under the CreativeML OpenRAIL-M licence
  (same terms as Stable Diffusion 1.5).
* Informative Drawings line-art annotator (lineart.onnx / contour.onnx)
  carolineec/informative-drawings, MIT licence. Copyright (c) 2022 Caroline Chan.
* IS-Net general-use (isnet-general-use.onnx), DIS (xuebinqin/DIS) via rembg,
  Apache License 2.0.

Software
--------
* stable-diffusion.cpp (leejet) - MIT licence; ggml - MIT licence;
  CUTLASS - BSD-3-Clause; libwebp / libwebm - BSD-3-Clause.
  Full texts in runtime\sd\*.txt.
* NVIDIA CUDA runtime and cuBLAS DLLs - NVIDIA CUDA Toolkit EULA
  (redistributable runtime components).
* GPUI (Zed Industries, distributed as gpui-pre) - Apache License 2.0.
* gpui-component / gpui-kit (Longbridge) - Apache License 2.0.
* Lucide icons - ISC licence.
* ONNX Runtime (statically linked via the ort crate) - MIT licence.
* Other Rust crates (image, resvg, rfd, serde, anyhow, ...) - MIT and/or Apache-2.0.

The Apache License 2.0 text: https://www.apache.org/licenses/LICENSE-2.0
The MIT licence text: https://opensource.org/license/mit
"@ | Set-Content -Encoding utf8 (Join-Path $Out 'LICENSES.txt')

# --- summary / zip -------------------------------------------------------------------
$size = (Get-ChildItem $Out -Recurse -File | Measure-Object Length -Sum).Sum
Step ("dist\TracePix ready: {0:N1} GB" -f ($size / 1GB))

if ($Zip) {
    $zipPath = Join-Path $Dist "TracePix-$version-win64.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    Step "zipping to $zipPath (this takes a while)"
    # Compress-Archive is limited to 2 GB per file on Windows PowerShell 5.1; use tar (bsdtar) instead.
    Push-Location $Dist
    try {
        & tar.exe -a -c -f $zipPath 'TracePix'
        if ($LASTEXITCODE -ne 0) { throw "tar failed ($LASTEXITCODE)" }
    } finally { Pop-Location }
    Step ("zip: {0:N1} GB" -f ((Get-Item $zipPath).Length / 1GB))
}
