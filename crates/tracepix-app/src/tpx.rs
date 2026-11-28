//! Facade over the conversion engine (`tracepix-core`). With the `mock` feature,
//! `convert` is replaced by an in-crate simulation for UI development.

pub use tracepix_core::*;

#[cfg(feature = "mock")]
pub use crate::mock::convert;
