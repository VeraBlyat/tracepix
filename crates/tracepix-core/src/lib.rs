//! TracePix core: photo -> clean CAD line drawing (SVG + DXF) with local generative AI
//! (SD 1.5 + ControlNet lineart through a bundled stable-diffusion.cpp `sd-cli.exe`,
//! plus small ONNX models via `ort`).
//!
//! Public contract: see [`api`]. Modules:
//! * [`runtime`]: locating / checking the bundled runtime folder.
//! * [`image_io`]: decoding, EXIF orientation, alpha flattening, resizing.
//! * [`cutout`]: IS-Net subject mask, clean-up, compositing, outline polygons.
//! * [`annotate`]: lineart / contour annotators -> ControlNet control image.
//! * [`sd`]: sd-cli command, process control, progress parsing.
//! * [`vectorize`]: threshold, skeleton, graph tracing, pruning, curve fitting.
//! * [`svg`], [`dxf`], [`preview`]: writers.

mod api;
pub use api::*;

pub mod annotate;
pub mod curves;
pub mod cutout;
pub mod dxf;
pub mod image_io;
pub mod onnx;
mod pipeline;
pub mod preview;
pub mod raster;
pub mod runtime;
pub mod sd;
pub mod svg;
pub mod tuning;
pub mod vectorize;

pub use dxf::svg_to_dxf;
pub use pipeline::{DebugOptions, convert, convert_with, default_filename, random_seed, trace_drawing};
pub use sd::Cancelled;

/// True if `err` is (or wraps) a cancellation.
pub fn is_cancelled(err: &anyhow::Error) -> bool {
    err.downcast_ref::<Cancelled>().is_some()
}
