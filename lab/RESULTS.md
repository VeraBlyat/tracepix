# TracePix ML lab — results (2026-11-26)

Scored with `eval/compare.mjs` against the 12 PixTrace references (tolerance = % of canvas diagonal).
**Ranking score ("combined") = F1@0.5% − 0.5 × noiseFar.** F1@1% saturates, so F1@0.5% / F1@0.25% are the
headline numbers. Every run was also judged by eye on contact sheets (`montage.mjs`, `render.mjs`), because
the metric barely punishes interior "crackle"/texture strokes (they sit within tolerance of real lines);
`ink` (geo-mean ink ratio, target ≈ 1) and the path/stroke ratio are used as density/fragmentation proxies.

## 1. Headline: before / after

| pipeline | F1@1% | F1@0.5% | F1@0.25% | precision | recall | noiseFar | ink (mean) |
|---|---|---|---|---|---|---|---|
| old non-AI engine (`eval/baseline`) | 0.820 | 0.738 | 0.637 | 0.842 | 0.850 | 0.110 | 0.92 |
| pure SD redraw, first try (`t2i-512`) | 0.894 | 0.787 | 0.625 | 0.911 | 0.898 | 0.012 | 0.90 |
| **lab best, Node prototype (`best3t10-fix` = `out-best/`)** | **0.937** | **0.873** | **0.780** | 0.960 | 0.920 | **0.009** | 0.99 |
| same config through the real Rust core (`tracepix-cli`, `best-config.json`, cached SD images) | 0.936 | 0.865 | 0.754 | 0.961 | 0.915 | 0.008 | 1.06 (geo) |
| metric-max variant (`best2-fix`, no normal-mode anti-crackle) | 0.942 | 0.881 | 0.789 | 0.956 | 0.933 | 0.009 | 0.98 (geo) |

The Rust number lacks three steps the core does not implement yet (trace pre-blur, ridge NMS, mask softness/island
rules, see §5); with them it should match the Node number. Worst-case noise (street-style 0.546, elderly 0.415 in
the baseline) is now 0.000 for both; the largest remaining noiseFar is eilean-donan 0.065.

## 2. Best configuration (summary; full machine-readable version in `best-config.json`)

**Architecture that won: "SD-gated annotator".** The generative pass is used as a *semantic gate*, not as the
geometry source:

1. IS-Net cutout (cutout flag) → mask clean-up (reject soft masks, drop islands < 5 % of the largest) → photo composited on white.
2. Control annotator: `lineart.onnx` (Buuta), long side 768, input BGR uint8, output already white-on-black.
3. SD1.5 fp16 + ControlNet lineart v1.1, txt2img, 768 long side (short side rounded to /64), 25 steps, CFG 7,
   dpm++2m/karras, control strength 1.2, seed any (hybrid is seed-robust), prompt "coloring book page of the subject,
   clean black line art, outline only, thin even black lines on a plain white background, simple, flat, no shading"
   + negative (see json). `--vae-tiling`, and `--params-backend cuda0` (or `--max-vram 0 --mmap`) to avoid
   "RAM graph capacity exceeded" when free RAM is short.
4. Trace annotator: `lineart.onnx` again at long side 1024 (normal) / 1536 (detailed), on the composited photo
   **pre-blurred with a Gaussian σ = 1.5 px (cutout only)** — this is the main anti-crackle step.
5. Vectorise the trace-annotator ink, keeping only pixels where the SD output has ink ≥ 0.4 within 3 px (gate),
   ridge-NMS, hysteresis 0.45/0.25 (normal) or 0.2/0.1 (detailed), texture suppression in normal mode, skeleton →
   strokes → Schneider Béziers; 2400-px canvas; 4-px white-filled subject outline under the 1.2-px strokes.
6. Full-frame photos (no cutout, or mask rejected): skip SD entirely and trace the annotator directly
   (SD1.5 turns busy full scenes into grey/colour photo-like images; see §4).

Why not "pure SD redraw → trace"? It loses on every metric (best pure variant F1@0.5% 0.852 vs 0.873), drifts
(see §3.4), invents 9–19 % of its strokes, varies a lot by seed (0.786–0.831), and at 768 px often returns colour
or photographic images. The annotator is pixel-registered to the photo, which is what the PixTrace references are.

## 3. Experiments

All runs: 12 examples, seed 42 unless noted, cutout/detailed as flagged per example. "SD s/img" is the mean
sd-cli wall time on the RTX 2060 *while other agents were compiling Rust on the same box* (so inflated, see §6);
"–" = no SD pass or cached images. Raw log: `runs/results.jsonl`; per-run reports and contact sheets in
`runs/<name>/report/index.html`.

### 3.1 Legend

| run(s) | what changed |
|---|---|
| direct, direct2 | trace the lineart annotator (768) directly, no SD; direct2 adds the mask rules (soft-mask rejection fixed ca-doro) |
| d-contour / d-coarse | contour.onnx / lineart_coarse.onnx instead of lineart.onnx (direct) |
| d-ann512 / d-ann1024 | annotator input long side 512 / 1024 (direct) |
| d-h25, d-h50, d-min40 | hysteresis 0.25/0.12, 0.5/0.25; min stroke 40 px (direct) |
| dt-a | texture suppression on all examples (direct, ann 1024) |
| pf-none / pf-med5 / pf-blur15 | photo pre-filter before the annotator: none / median 5 / Gaussian σ1.5 (direct + ridge) |
| t2i-512b | SD txt2img, research.md prompt, ctrl 1.0, 512, trace SD output |
| p2-512 | "coloring book" prompt + stronger negatives |
| c08 / c12, cfg5 / cfg9 | control strength 0.8 / 1.2; CFG 5 / 9 (research prompt) |
| i2i60 / i2i75 | img2img from annotator lines (black on white), strength 0.6 / 0.75 |
| p2c12-512/640/768 | coloring-book prompt, ctrl 1.2, at 512 / 640 / 768 |
| -cap / -euler / -s15 | caption as subject / euler+discrete / 15 steps |
| -s1, -s2, bon-heur, bon-oracle | seeds 1, 2; best-of-3 by the no-reference heuristic (fewest short fragments + least solid fill) and by the oracle |
| p3-512-pure, p3-…-i2i85/95 | weighted line-art prompt + ridge NMS; txt2img vs img2img 0.85/0.95 from the annotator lines |
| hyb-a / hyb-g | hybrid gates: annotator kept where SD has ink (a) / SD kept where annotator has ink (g) |
| hyb-r2/r3/r5, -t25 | gate radius 2/3/5 px, threshold 0.25 |
| hybt…, -det1/2/3 | + texture suppression in normal mode; denser detailed settings (ann 1536, hyst 0.2/0.1, min 12) |
| nogate-det2 | same as hybt-det2 without the SD gate (isolates SD's contribution) |
| best512 / best768 | hybrid + full-frame → direct, SD at 512 / 768 (best768 = the core's interim LAB_DEFAULTS) |
| ridge-a / ridge-b | + ridge NMS σ1.0 / σ1.5 |
| best2-512-s42/s1/s2 | hybrid seed robustness at 512 |
| ac-* | normal-mode anti-crackle: higher threshold / texture density 0.08 / stricter gate / min length 40 / all |
| best2-fix, best3t10-fix, final-fix | after the marching-squares outline fix: metric-max / **chosen best** / fast preset (512, 15 steps) |
| p3-768-pure, p3-512-pure-s1/s2 | pure SD p3 prompt at 768; seeds 1, 2 |
| ds8-512-pure, ds8-pure-t25/t15 | **alternative checkpoint DreamShaper 8** (SD1.5 fine-tune, CreativeML OpenRAIL-M), pure SD, thresholds 0.5 / 0.25 / 0.15 |
| cli-bestcfg-blur | Rust core fed pre-blurred photos to emulate the pre-blur (confounded: the Rust mask then loses daffodil stems; ca-doro failed while the GPU was busy) |
| cli-* | the same through `tracepix-cli convert --generated` (real Rust core): interim default, best-config.json, two config-only crackle mitigations |

### 3.2 Table

| run | F1@1% | F1@0.5% | F1@0.25% | P | R | noiseFar | ink (geo) | combined | SD s/img |
|---|---|---|---|---|---|---|---|---|---|
| **baseline (old engine)** | 0.820 | 0.738 | 0.637 | 0.842 | 0.850 | 0.110 | 0.92 (mean) | 0.683 | – |
| direct | 0.905 | 0.831 | 0.705 | 0.947 | 0.884 | 0.007 | 0.97 | 0.827 | – |
| direct2 | 0.928 | 0.853 | 0.722 | 0.943 | 0.921 | 0.008 | 1.02 | 0.849 | – |
| d-contour | 0.898 | 0.811 | 0.681 | 0.955 | 0.858 | 0.014 | 0.61 | 0.804 | – |
| d-coarse | 0.921 | 0.847 | 0.708 | 0.946 | 0.907 | 0.006 | 1.06 | 0.844 | – |
| d-ann512 | 0.910 | 0.826 | 0.666 | 0.944 | 0.893 | 0.008 | 0.81 | 0.822 | – |
| d-ann1024 | 0.932 | 0.857 | 0.736 | 0.942 | 0.930 | 0.009 | 1.19 | 0.853 | – |
| d-h25 | 0.930 | 0.855 | 0.721 | 0.939 | 0.928 | 0.009 | 1.05 | 0.851 | – |
| d-h50 | 0.907 | 0.824 | 0.700 | 0.949 | 0.880 | 0.008 | 0.85 | 0.820 | – |
| d-min40 | 0.925 | 0.848 | 0.716 | 0.943 | 0.915 | 0.008 | 0.99 | 0.844 | – |
| dt-a | 0.929 | 0.839 | 0.702 | 0.942 | 0.923 | 0.011 | 0.72 | 0.833 | – |
| pf-none | 0.940 | 0.869 | 0.763 | 0.942 | 0.943 | 0.008 | 1.20 | 0.865 | – |
| pf-med5 | 0.929 | 0.862 | 0.764 | 0.950 | 0.916 | 0.009 | 0.86 | 0.858 | – |
| pf-blur15 | 0.936 | 0.869 | 0.768 | 0.946 | 0.932 | 0.009 | 0.95 | 0.865 | – |
| t2i-512b | 0.912 | 0.800 | 0.634 | 0.899 | 0.933 | 0.018 | 0.95 | 0.792 | – |
| p2-512 | 0.928 | 0.837 | 0.677 | 0.919 | 0.944 | 0.024 | 0.89 | 0.825 | 13.2 |
| c08-512 | 0.906 | 0.794 | 0.623 | 0.880 | 0.942 | 0.034 | 1.00 | 0.777 | 11.6 |
| c12-512 | 0.914 | 0.807 | 0.644 | 0.916 | 0.920 | 0.015 | 0.90 | 0.800 | 11.5 |
| cfg5-512 | 0.909 | 0.801 | 0.635 | 0.894 | 0.934 | 0.022 | 1.00 | 0.789 | 11.4 |
| cfg9-512 | 0.913 | 0.800 | 0.631 | 0.909 | 0.924 | 0.013 | 0.87 | 0.793 | 11.4 |
| i2i60-512 | 0.831 | 0.723 | 0.581 | 0.961 | 0.762 | 0.007 | 0.51 | 0.720 | 8.8 |
| i2i75-512 | 0.883 | 0.783 | 0.632 | 0.958 | 0.840 | 0.007 | 0.63 | 0.779 | 9.8 |
| p2c12-512 | 0.927 | 0.831 | 0.668 | 0.923 | 0.936 | 0.016 | 0.87 | 0.823 | 14.4 |
| p2c12-640 | 0.915 | 0.822 | 0.671 | 0.900 | 0.942 | 0.036 | 1.03 | 0.803 | 26.4 |
| p2c12-768 | 0.926 | 0.836 | 0.693 | 0.917 | 0.945 | 0.025 | 1.00 | 0.823 | 49.4 |
| p2c12-512-cap | 0.925 | 0.829 | 0.668 | 0.931 | 0.922 | 0.012 | 0.85 | 0.823 | 12.7 |
| p2c12-512-euler | 0.927 | 0.831 | 0.669 | 0.926 | 0.932 | 0.014 | 0.87 | 0.824 | 28.9 |
| p2c12-512-s15 | 0.927 | 0.832 | 0.670 | 0.923 | 0.936 | 0.016 | 0.88 | 0.824 | 24.4 |
| p2c12-512-s1 | 0.914 | 0.806 | 0.634 | 0.905 | 0.934 | 0.025 | 0.88 | 0.793 | 15.9 |
| p2c12-512-s2 | 0.898 | 0.785 | 0.614 | 0.874 | 0.938 | 0.040 | 0.94 | 0.766 | 18.8 |
| bon-heur | 0.926 | 0.829 | 0.667 | 0.911 | 0.954 | 0.022 | 0.94 | 0.818 | – |
| bon-oracle | 0.932 | 0.840 | 0.673 | 0.924 | 0.945 | 0.019 | 0.90 | 0.831 | – |
| p3-512-pure | 0.926 | 0.838 | 0.681 | 0.903 | 0.958 | 0.032 | 0.98 | 0.822 | 14.8 |
| p3-512-i2i85-pure | 0.935 | 0.850 | 0.694 | 0.945 | 0.931 | 0.013 | 0.80 | 0.844 | 14.9 |
| p3-512-i2i95-pure | 0.938 | 0.852 | 0.694 | 0.944 | 0.938 | 0.013 | 0.81 | 0.845 | 32.2 |
| hyb-a | 0.927 | 0.848 | 0.714 | 0.947 | 0.914 | 0.007 | 0.95 | 0.845 | 11.6 |
| hyb-g | 0.926 | 0.831 | 0.670 | 0.943 | 0.916 | 0.007 | 0.83 | 0.827 | – |
| hyb-r3 | 0.929 | 0.854 | 0.728 | 0.945 | 0.921 | 0.009 | 1.07 | 0.850 | – |
| hyb-r5 | 0.930 | 0.855 | 0.732 | 0.943 | 0.925 | 0.009 | 1.14 | 0.851 | – |
| hyb-r2 | 0.929 | 0.851 | 0.722 | 0.948 | 0.918 | 0.009 | 1.00 | 0.846 | – |
| hyb-t25 | 0.931 | 0.855 | 0.731 | 0.942 | 0.929 | 0.009 | 1.13 | 0.851 | – |
| hybt | 0.931 | 0.857 | 0.731 | 0.948 | 0.921 | 0.008 | 0.94 | 0.853 | – |
| hybt-g6r2 | 0.920 | 0.833 | 0.700 | 0.962 | 0.887 | 0.007 | 0.75 | 0.830 | – |
| hybt-g5r3 | 0.930 | 0.854 | 0.727 | 0.955 | 0.912 | 0.007 | 0.89 | 0.850 | – |
| hybt-det1 | 0.931 | 0.858 | 0.738 | 0.948 | 0.921 | 0.008 | 1.01 | 0.854 | – |
| hybt-det2 | 0.934 | 0.862 | 0.743 | 0.948 | 0.926 | 0.008 | 1.05 | 0.858 | – |
| nogate-det2 | 0.940 | 0.865 | 0.751 | 0.942 | 0.942 | 0.008 | 1.17 | 0.861 | – |
| hyb768-det2 | 0.937 | 0.865 | 0.750 | 0.955 | 0.924 | 0.008 | 1.06 | 0.861 | – |
| best512 | 0.940 | 0.870 | 0.755 | 0.946 | 0.939 | 0.008 | 1.10 | 0.866 | – |
| best768 | 0.943 | 0.873 | 0.760 | 0.954 | 0.937 | 0.008 | 1.10 | 0.869 | – |
| ridge-a | 0.943 | 0.876 | 0.772 | 0.953 | 0.937 | 0.008 | 1.12 | 0.872 | – |
| ridge-b | 0.942 | 0.874 | 0.766 | 0.953 | 0.936 | 0.009 | 1.00 | 0.870 | – |
| best2-512-s42 | 0.938 | 0.875 | 0.777 | 0.948 | 0.934 | 0.009 | 0.94 | 0.870 | – |
| best2-512-s1 | 0.935 | 0.871 | 0.773 | 0.945 | 0.932 | 0.009 | 0.96 | 0.866 | – |
| best2-512-s2 | 0.936 | 0.871 | 0.774 | 0.945 | 0.933 | 0.009 | 0.97 | 0.867 | – |
| ac-h45 | 0.939 | 0.877 | 0.782 | 0.960 | 0.923 | 0.008 | 0.89 | 0.873 | – |
| ac-tex08 | 0.930 | 0.853 | 0.753 | 0.948 | 0.917 | 0.013 | 0.79 | 0.847 | – |
| ac-gate | 0.939 | 0.877 | 0.783 | 0.958 | 0.926 | 0.009 | 0.92 | 0.873 | – |
| ac-min | 0.942 | 0.879 | 0.782 | 0.958 | 0.930 | 0.008 | 0.92 | 0.875 | – |
| ac-all | 0.932 | 0.858 | 0.759 | 0.957 | 0.912 | 0.009 | 0.77 | 0.854 | – |
| best2-fix | 0.942 | 0.881 | 0.789 | 0.956 | 0.933 | 0.009 | 0.98 | 0.876 | – |
| best3t10-fix | 0.937 | 0.873 | 0.780 | 0.960 | 0.920 | 0.009 | 0.91 | 0.869 | – |
| final-fix | 0.934 | 0.868 | 0.774 | 0.953 | 0.920 | 0.009 | 0.91 | 0.864 | – |
| cli-default-best768gen | 0.939 | 0.870 | 0.757 | 0.952 | 0.930 | 0.009 | 1.21 | 0.865 | – |
| cli-bestcfg | 0.935 | 0.865 | 0.753 | 0.961 | 0.914 | 0.008 | 1.06 | 0.861 | – |
| cli-rs1 | 0.932 | 0.860 | 0.743 | 0.962 | 0.907 | 0.009 | 0.91 | 0.856 | – |
| cli-rs2 | 0.933 | 0.863 | 0.750 | 0.962 | 0.909 | 0.008 | 0.95 | 0.859 | – |
| p3-768-pure | 0.929 | 0.850 | 0.716 | 0.911 | 0.960 | 0.026 | 1.06 | 0.837 | 29.5 |
| p3-512-pure-s1 | 0.925 | 0.845 | 0.695 | 0.898 | 0.962 | 0.032 | 1.05 | 0.829 | 11.4 |
| p3-512-pure-s2 | 0.911 | 0.824 | 0.671 | 0.872 | 0.969 | 0.047 | 1.12 | 0.800 | 11.4 |
| ds8-512-pure | 0.738 | 0.629 | 0.505 | 0.958 | 0.649 | 0.007 | 0.37 | 0.625 | 11.4 |
| ds8-pure-t25 | 0.894 | 0.799 | 0.652 | 0.951 | 0.854 | 0.011 | 0.70 | 0.794 | – |
| ds8-pure-t15 | 0.920 | 0.837 | 0.691 | 0.947 | 0.902 | 0.011 | 0.83 | 0.831 | – |
| cli-bestcfg-blur | 0.907 | 0.846 | 0.753 | 0.963 | 0.870 | 0.010 | 0.86 | 0.841 | – |

### 3.3 What the sweeps showed

- **Annotator:** lineart.onnx > lineart_coarse (−0.006) > contour.onnx (−0.04, misses interior lines, ink 0.61).
  Higher annotator resolution helps tracing (512: 0.826, 768: 0.853, 1024: 0.857; 1536 for detailed adds +0.004),
  but the *control* image stays at 768 (it is resized to the SD size anyway).
- **Prompt** matters more than CFG/sampler: the coloring-book prompt gives +0.05 over the research prompt for pure SD.
  Captions as subject did not help (0.829 vs 0.831), so the app does not need a subject text.
  CFG 5/7/9, dpm++2m-karras vs euler-discrete, 15 vs 25 steps: all within ±0.002.
- **Control strength:** 0.8 drifts and invents more (F1 −0.01, invented ink 19 %); 1.2 is the best compromise.
- **img2img** from the annotator lines: at 0.6–0.75 it under-draws (recall 0.76–0.84); at 0.85–0.95 it is the best
  *pure* SD mode (0.850–0.852, noiseFar 0.013) because the white init keeps the output a clean drawing. Useful if a
  pure-SD style is ever wanted; not needed for the gated pipeline.
- **Resolution:** pure SD 512 0.831, 640 0.822, 768 0.836; in the gated pipeline 512 ≈ 768 (0.868 vs 0.873),
  so 512 / 15 steps is a valid fast preset.
- **Seeds:** pure SD varies 0.786–0.831 by seed; the best-of-3 heuristic recovers most of the gap to the oracle
  (0.829 vs seed mean 0.808, oracle 0.840). The gated pipeline is seed-robust (0.871–0.875), so best-of-N is **not** used.
- **Post-processing** gave the biggest gains: soft-mask rejection (+0.02, ca-doro), denser detailed settings
  (+0.005), ridge NMS (+0.003 F1@0.5 %, +0.012 F1@0.25 %), pre-blur σ1.5 on cutout subjects (ink 1.25 → 1.03 at equal
  F1; removes the halftone/wood-grain crackle; median-5 removes too much).
- **Crackle (the core's priority issue)** comes from soft, wide annotator responses on texture (wood grain, rush
  seat, vintage-print halftone, foliage) being thresholded low and skeletonised into cell networks. Texture
  suppression cannot remove these cells because they are junction-to-junction bridges (always kept), and a higher
  threshold alone loses real lines. What works: **pre-blur σ1.5 before the trace annotator** (main effect; see
  `scratch/attr.png`: none / ridge only / ridge + blur / pure SD), then ridge NMS, then in normal mode hysteresis
  0.45/0.25 + min stroke 40 + texture density 0.10 (chair F1@0.5 % 0.958 → 0.976, strokes 2.6× instead of 7.8× the
  reference count). Cost: −0.008 mean F1@0.5 % (elderly/street lose a few faint fold lines). Prompt changes do not
  fix crackle in this design because the strokes come from the annotator, not from SD.
- **Config-only mitigations in the current Rust core** (no pre-blur/ridge): `cli-rs1` (detailed hysteresis
  0.3/0.15 + texture suppression) and `cli-rs2` lower the ink but leave visible cell networks on
  daffodils/oak/butterfly/ikebana (`scratch/rs1.png`). The core needs the pre-blur step (and ridge NMS).

### 3.4 Geometry drift of the SD output (`drift.mjs`)

Distance from SD-output skeleton pixels to the annotator skeleton (1024-px grid; > 12 px counts as "invented"):

| run | median drift | mean drift (matched) | invented ink |
|---|---|---|---|
| p2c12-512 (ctrl 1.2) | 1.41 px (0.11 % diag) | 1.81 px | 10.9 % |
| p2-512 (ctrl 1.0) | 1.41 px | 1.98 px | 13.4 % |
| c08-512 (ctrl 0.8) | 2.0 px | 2.55 px | 19.4 % |
| p2c12-768 (ctrl 1.2) | 1.0 px | 1.65 px | 8.7 % |

Drift is small (about 0.1 % of the diagonal), but the invented 9–19 % is what costs pure-SD precision. The gated design
avoids both because geometry always comes from the annotator.

## 4. Per-example weak spots (best config, `out-best/`)

| example | F1@0.5 % | issue |
|---|---|---|
| eilean-donan | 0.602 | Full scene, normal mode. PixTrace *invents* a stylisation (a few long ruled water lines, a handful of ridge lines); we trace real ripples, reflections and hillside texture (noiseFar 0.065). SD1.5 at 512–768 renders this scene as a grey photo, so the gate cannot help. |
| vintage-daffodils | 0.821 | Halftone print texture; the reference has invented, evenly spaced petal ribs that we do not draw (recall 0.86). |
| goose-pagoda | 0.823 | Detailed full scene: the reference redraws conifers as needle starbursts and brickwork as regular courses (74 diagonals of strokes); we draw 25 → recall 0.81, ink 0.34. |
| elderly-pedestrian | 0.830 | Normal-mode anti-crackle removes some faint face/fold lines; the feet are lost where the IS-Net mask is thin. |
| ca-doro | 0.857 | IS-Net is unsure (soft mask) → full-frame fallback, so the canal and the neighbouring facade are drawn; PixTrace cuts at the canal. The Rust core currently accepts this mask and cuts out a partial facade. |
| apatura-ilia | 0.902 | A fruit next to the butterfly is a separate mask island (8.7 % of the butterfly) and is drawn; PixTrace drops it. A 10 % island rule fixes it but drops a real daffodil leaf. |
| lindaraja-mirador | 0.930 | Good F1 but half the reference density (ink 0.49): the reference redraws the tile field as a clean geometric pattern. |
| chair, jug, ikebana, oak, street | 0.90–0.98 | Good; some residual texture on the rockers and the seat front. |

## 5. Post-processing spec (exact, for the Rust port)

Coordinates: photo → canvas long side 2400, short side round(2400 · aspect). All intermediate grids are filled
(stretched) to the photo aspect, x and y scale independently, so registration is exact.

1. **IS-Net** (cutout flag only): 1024×1024 Lanczos, x/255 − 0.5, output[0] min-max → 0..255, Lanczos back to photo size.
2. **Mask rules** (`lib/prep.mjs cleanMask`): softness = #(25 < m < 230) / #(m ≥ 128); if > 0.6 → reject the mask
   (no cutout, full-frame path). Islands: 8-connected components of m ≥ 128 smaller than 0.05 × the largest are zeroed
   (with their soft fringe within 2 px). Holes are kept. *(The Rust core keeps only the largest component and fills
   holes: that loses a daffodil stem/leaf when the mask splits, and it has no softness rejection.)*
3. **Composite**: rgb · a + 255 · (1 − a), a = m / 255 (soft alpha).
4. **Control annotator**: lineart.onnx on the composite resized (Lanczos) to long side 768 (multiples of 8); channel 0
   of the output (already inverted), cropped to H×W; resized (Lanczos) to the SD size W×H = long side 768, short side
   round(short · 768 / long / 64) · 64; saved as 8-bit RGB, white lines on black.
5. **sd-cli** as in best-config.json; the output is read as gray, ink = 1 − gray / 255.
6. **Trace annotator**: composite → Gaussian blur σ = 1.5 px at photo resolution (cutout only; the examples are at most
   1400 px long, so for larger photos apply it on a 1400-px-long-side copy) → lineart.onnx at long side 1024 (normal)
   or 1536 (detailed). Full-frame photos: no blur.
7. **Vectorise** (`lib/vec.mjs`), trace grid long side 1536, bilinear resize of the trace-annotator ink:
   1. Gate (cutout only): SD ink resized to the grid, square max filter radius 3 px; annotator ink set to 0 where
      that maximum < 0.4.
   2. Ridge NMS: s = Gaussian(m, σ 1.0); Hessian by central differences (dxy from the 4 diagonals / 4);
      λ1 = tr/2 − sqrt(max(0, tr²/4 − det)); skip the pixel (set 0) if λ1 ≥ 0; normal n = (dxy, λ1 − dxx)
      (fallback (λ1 − dyy, dxy)), normalised; keep m(p) only if s(p) ≥ s(p + n) and s(p) ≥ s(p − n) (bilinear), else 0.
   3. Hysteresis (8-connected): normal high 0.45 / low 0.25; detailed 0.2 / 0.1 (full-frame inherits the mode value).
   4. Clip to the mask (bilinear resize, ≥ 0.5) dilated by 3 px; clear the 1-px border; remove 8-connected
      components < 12 px.
   5. Zhang–Suen thinning + staircase removal; skeleton graph walk split at junctions (degree ≠ 2).
   6. Gap linking: free ends ≤ 7 px apart facing each other (opposition ≥ 0.6, direction toward the other ≥ 0.5),
      greedy by distance · (2 − opposition), up to 6 rounds.
   7. Filter: junction–junction bridges kept if ≥ 2 px; spurs kept if ≥ spurLen (normal 16, detailed 6);
      free strokes kept if ≥ minLen (normal 40, detailed 12).
   8. Texture suppression (normal mode with cutout only): D = Gaussian(skeleton of the kept strokes, σ 6); drop strokes
      shorter than 40 px whose mean D > 0.10.
   9. Curve fit per stroke (`lib/trace.cjs` = server/lib/curves.js): points + 0.5 scaled to the canvas, Gaussian point
      smoothing σ 2.0 grid px, dedupe < 0.3, corner split (turn > 55° over ±5 points, local max), straight pieces
      (deviation < min(0.8, err / 2)) → L, else Schneider cubic fit, max error 1.6 grid px (scaled), near-straight
      cubics → L.
8. **SVG**: reference structure: `<g id="subject-outline">` (marching squares on the trace-grid mask, blur 1.2, iso 0.5,
   **4-px zero padding** so border-touching subjects close (1 px was a bug inherited from server/lib/engine.js),
   RDP 0.6, integer coordinates, fill white, evenodd, stroke 4), then `<defs/>`, then flat
   `<path fill="none" stroke="black" stroke-width="1.2">`, one per stroke.
9. **Detailed vs normal**: trace annotator 1536 vs 1024; hysteresis 0.2/0.1 vs 0.45/0.25; minLen 12 vs 40; spur 6 vs 16;
   texture suppression off vs on. SD settings are identical.

## 6. Alternatives tried

- **DreamShaper 8** (SD1.5 fine-tune, 2.1 GB fp16, CreativeML OpenRAIL-M; downloaded to `lab/altmodels/` for the test and deleted afterwards): with the same prompt and ControlNet it draws very light grey, clean lines with less texture than
  base SD1.5 (`scratch/ds8.png`). At threshold 0.5 it under-draws (F1@0.5 % 0.629); at 0.15 it ties base SD (0.837 vs
  0.838 pure). It is not a clear win, so it is **not kept**. If a pure-SD style is wanted later, it is the most
  promising base (with img2img 0.9 from the annotator lines).
- **img2img** (annotator lines as init) at 0.85–0.95: the best pure-SD mode, still below the gated pipeline.
- **SDXL + lineart ControlNet (quantised)**: not attempted. Free RAM was 4–5 GB during the session (other agents were
  compiling), SD1.5 already hit "RAM graph capacity exceeded", and the gated design gets no geometry from SD, so a
  larger model could only improve the gate, which already passes almost everything. Not worth the 6 GB VRAM budget.
- **contour.onnx** and **lineart_coarse.onnx**: both lose to lineart.onnx (§3.3).
- **Best-of-N seeds** with a no-reference heuristic (Q = −(shortFrac + 2·fillFrac), shortFrac = share of strokes
  < 1 % of the trace diagonal, fillFrac = share of ink pixels with a fully inked 5×5 neighbourhood): helps pure SD
  (+0.02 over the seed mean) but is unnecessary for the gated pipeline (seed spread 0.004).

## 7. Run time

Measured end-to-end through the real Rust core (`tracepix-cli convert`, release build, includes IS-Net, both
annotators, sd-cli with model load, vectorising and SVG/preview), RTX 2060 6 GB, with other agents compiling Rust
on the same machine (`timing.mjs`):

| preset | chair (normal, cutout) | daffodils (detailed, cutout) | street-style (normal, cutout) |
|---|---|---|---|
| default (768, 25 steps, vae tiling) | 38.0 s / 38.1 s | 30.5 s | 31.2 s |
| fast (512, 15 steps) | 16.5 s | 22.4 s | 14.5 s |

Full-frame photos skip SD: 3–7 s (dense scenes up to about 70 s in the current Rust vectoriser for ca-doro when
it takes the SD path; the Node vectoriser needs 1–3 s per image, so that is a Rust hot spot worth profiling).
sd-cli alone: 512 / 25 steps ≈ 12–14 s, 768 / 25 steps ≈ 25–30 s on the 2060 (2.5 it/s at 512).
The RTX 4050 laptop GPU (Ada, 6 GB) is roughly 1.3–1.6× a 2060 on SD1.5 fp16, so expect about 20–30 s at the
default and 10–15 s with the fast preset, well under the 60 s target. With 16 GB RAM, keep `--params-backend cuda0`
(or `--max-vram 0 --mmap`): without it sd.cpp parks the UNet in host RAM and fails when free RAM is short.

## 8. Honest limits (what PixTrace does that we cannot)

- **Invention / stylisation.** PixTrace's generative redraw replaces texture with idealised strokes: ruled water
  lines and a few ridge lines (Eilean Donan), needle starbursts and regular brick coursing (pagoda), clean tile
  geometry (Lindaraja), evenly spaced petal ribs and leaf veins (daffodils, ikebana). Our geometry comes from an edge
  annotator, so we either trace texture or drop it; we never invent clean replacement strokes. SD1.5 + lineart
  ControlNet at 512–768 cannot do this reliably either: on busy full scenes it outputs grey or colour photo-like
  images, and its own strokes drift and are 9–19 % invented.
- **Perspective straightening / re-composition** (San Miniato hero): not implemented; it would need a separate
  vanishing-point / homography step before drawing.
- **Semantic omission at the object level** (dropping an earring, a bag monogram, a stray fruit, printed captions):
  we only drop what the mask or the texture rules remove.
- **Density on dense detailed scenes** is about half of PixTrace's (pagoda 0.34, Lindaraja 0.49 ink ratio).
- **Masks**: IS-Net is unreliable on facades filling the frame (ca-doro → full-frame fallback) and keeps nearby
  objects (the fruit next to the butterfly).
- The metric itself favours pixel-registered tracing; our gains are largest on F1@0.25 % (+0.14 over the
  baseline), meaning lines sit where PixTrace's sit, but stylistic "cleanness" is only partially measured.

## 9. Hand-off to the Rust core (what `best-config.json` cannot express yet)

Verified: `best-config.json` loads with `Tuning::from_json` and runs through `tracepix-cli` (F1@0.5 % 0.865 on cached
SD images; `runs/cli-bestcfg`). To reach the Node numbers and remove the crackle, the core needs, in priority order:

1. **Trace pre-blur** (`_extTracePrefilterBlurSigma_cutoutOnly` = 1.5): Gaussian blur of the composited photo before
   the *trace* annotator only (not the control annotator), cutout mode only. Main anti-crackle fix.
2. **Ridge NMS** (`_extRidge…`, σ 1.0) before hysteresis (§5 step 7.2).
3. **Mask rules**: reject soft masks (softness > 0.6 → full-frame path) and keep islands ≥ 5 % of the largest
   component instead of only the largest (§5 step 2).
4. **Full-frame override**: no texture suppression when there is no cutout (`_extFullFrameTextureSigma` = 0); with
   the current flat `normal` section, normal full-frame photos (ca-doro, eilean) get it too.
5. Optional: the fast preset (`_extFastPreset`) as a user-facing "Draft" quality.

## 10. Files

- `pipeline.mjs` (driver; `--set` overrides), `lib/prep.mjs` (IS-Net, mask rules, annotators), `lib/vec.mjs`
  (vectoriser), `lib/trace.cjs` (thinning/tracing/curve fitting from server/lib with the outline fix),
  `configs/*.json` (all configs; `best3.json` + `normal.vec.texDens = 0.10` = best), `batch.sh`, `cmp.mjs`,
  `table.mjs`, `montage.mjs`, `render.mjs`, `drift.mjs`, `bestofn.mjs`, `cli-eval.mjs` (Rust pipeline scoring),
  `timing.mjs`, `make-out-best.mjs`.
- `out-best/`: the 12 SVGs, `gen/` (SD gate images), `index.html` contact sheet (photo | reference | ours | SD output |
  overlay), `report.json`, `summary.md`.
- `runs/<name>/`: every experiment (SVGs, SD images, report + contact sheet), `runs/results.jsonl`.
- `cache/`: masks, annotator maps, control images and SD outputs (about 0.3 GB, deletable).
