//! The layers that answer "which branch was this one created from?",
//! from most to least certain: notes, reflog, merge request target, topology.

pub mod notes;
pub mod provider;
pub mod reflog;
pub mod topology;
