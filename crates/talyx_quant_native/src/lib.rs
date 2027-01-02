//! Native Quant frontend. Host owns transport, authorization, panel/workspace
//! persistence and worker/process lifetime. No networking or filesystem in this crate.
mod contract;
mod panel;
mod report;
mod ui;
pub use contract::*;
pub use panel::*;
