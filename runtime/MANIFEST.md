# TracePix runtime manifest

Downloaded 2026-11-26 by the ML lab agent. Sizes verified against `docs/research.md` (all match).
Smoke test: `sd-cli.exe` ran SD1.5 + ControlNet lineart at 512x512, 25 steps dpm++2m/karras on the RTX 2060 (CUDA)
in about 14 s wall, 2.5 it/s. Windows did **not** block the unsigned DLLs on this machine (Smart App Control not active here; still sign for shipping, see issue #2379).

## runtime\sd\  (stable-diffusion.cpp release `master-1133-52491bd`, extracted flat from two zips, zips deleted)
Sources:
- https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1133-52491bd/sd-master-52491bd-bin-win-cuda12-x64.zip (413,198,691 B)
- https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1133-52491bd/cudart-sd-bin-win-cu12-x64.zip (563,452,046 B)

Licences: stable-diffusion.cpp MIT (`stable-diffusion.cpp.txt`), ggml MIT (`ggml.txt`), CUTLASS BSD-3-Clause (`cutlass.txt`),
libwebp/libwebm BSD-3-Clause (`libwebp.txt`, `libwebm.txt`), CUDA runtime/cuBLAS DLLs: NVIDIA CUDA Toolkit EULA (redistributable runtime components).

| file | bytes |
|---|---|
| cublas64_12.dll | 113,716,224 |
| cublasLt64_12.dll | 674,667,520 |
| cudart64_12.dll | 573,952 |
| cutlass.txt | 1,574 |
| ggml-base.dll | 742,912 |
| ggml-cpu-alderlake.dll | 992,768 |
| ggml-cpu-cannonlake.dll | 1,038,336 |
| ggml-cpu-cascadelake.dll | 1,039,872 |
| ggml-cpu-haswell.dll | 994,304 |
| ggml-cpu-icelake.dll | 1,039,872 |
| ggml-cpu-sandybridge.dll | 1,014,784 |
| ggml-cpu-skylakex.dll | 1,038,336 |
| ggml-cpu-sse42.dll | 852,992 |
| ggml-cpu-x64.dll | 854,016 |
| ggml-cuda.dll | 382,631,424 |
| ggml.dll | 58,368 |
| ggml.txt | 1,099 |
| libsharpyuv.dll | 24,576 |
| libwebm.txt | 1,526 |
| libwebp.dll | 373,248 |
| libwebp.txt | 1,526 |
| libwebpdemux.dll | 20,480 |
| libwebpmux.dll | 41,984 |
| sd-cli.exe | 584,192 |
| sd-server.exe | 2,021,376 |
| stable-diffusion.cpp.txt | 1,082 |
| stable-diffusion.dll | 117,581,312 |
| start-server.bat | 1,127 |
| start-server.sh | 1,381 |
| webm.dll | 328,192 |

## runtime\models\

| file | bytes | source | licence |
|---|---|---|---|
| v1-5-pruned-emaonly-fp16.safetensors | 2,132,696,762 | https://huggingface.co/Comfy-Org/stable-diffusion-1.5/resolve/main/v1-5-pruned-emaonly-fp16.safetensors | CreativeML OpenRAIL-M (use restrictions must be passed on to users) |
| control_v11p_sd15_lineart_fp16.safetensors | 722,601,100 | https://huggingface.co/comfyanonymous/ControlNet-v1-1_fp16_safetensors/resolve/main/control_v11p_sd15_lineart_fp16.safetensors | OpenRAIL (lllyasviel/ControlNet-v1-1) |
| lineart.onnx | 17,178,141 | https://huggingface.co/Buuta/controlnet_aux_onnx/resolve/main/lineart.onnx | MIT weights (Informative Drawings / sk_model.pth), Apache-2.0 wrapper |
| lineart_coarse.onnx | 17,178,141 | https://huggingface.co/Buuta/controlnet_aux_onnx/resolve/main/lineart_coarse.onnx | same as lineart.onnx (lab-only extra, for the coarse-annotator experiment) |
| contour.onnx | 8,602,686 | https://huggingface.co/ipsilondev/informative-drawings-onnx/resolve/main/contour.onnx | MIT |
| isnet-general-use.onnx | 178,648,008 | https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx | Apache-2.0 (xuebinqin/DIS); rembg MIT |

Annotator validation: lineart.onnx on the rocking-chair photo at 768 px gives mean 0.04 (dark) with bright lines, i.e. the output is already inverted (white-on-black) as documented. Output H/W are padded up to a multiple of 4.
