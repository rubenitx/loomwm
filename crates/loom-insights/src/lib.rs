//! Local activity statistics for loomwm: what was focused, switched and run, kept for thirty
//! days on this computer only, plus the Markdown report and the embedded changelog.
//!
//! The aggregation ([`Recorder`], [`Summary`], [`report`]) is pure and unit-tested; only
//! [`store`] touches files and threads.

pub mod changelog;
pub mod date;
pub mod recorder;
pub mod report;
pub mod store;
pub mod summary;

pub use date::Moment;
pub use recorder::{Data, DayStats, Focus, Recorder};
pub use store::{Clock, Flusher, Insights, Reading, State};
pub use summary::{Summary, format_duration, percent};
