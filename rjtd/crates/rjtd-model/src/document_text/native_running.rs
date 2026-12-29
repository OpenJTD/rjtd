#[cfg(feature = "rendering")]
mod render;
mod source;

#[cfg(feature = "rendering")]
pub(crate) use render::*;

pub use source::NativeRunningSource as DocumentRunningTextSourceCandidate;
pub(crate) use source::running_number_setting;
