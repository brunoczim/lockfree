#[cfg(feature = "loom")]
pub(crate) use loom::sync;

#[cfg(not(feature = "loom"))]
pub(crate) use std::sync;

#[cfg(feature = "loom")]
pub(crate) use loom::cell;

#[cfg(not(feature = "loom"))]
pub(crate) use std::cell;

#[cfg(feature = "loom")]
pub(crate) use loom::alloc;

#[cfg(not(feature = "loom"))]
pub(crate) use std::alloc;

mod util;

pub mod hp;

pub mod collections;
