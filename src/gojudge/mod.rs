//! go-judge（criyle/go-judge v1.14）の REST API。

pub mod client;
pub mod types;

pub use client::{Client, Error};
pub use types::*;
