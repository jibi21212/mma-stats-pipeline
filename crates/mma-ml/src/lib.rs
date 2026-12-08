//! Fight-outcome prediction and fighter-style analysis for UFC data, in Rust.
//!
//! The pipeline, in dependency order:
//!
//! 1. [`history`] replays every decisive fight chronologically and records
//!    each fighter's state *before* each fight (no temporal leakage).
//! 2. [`features`] turns two snapshots into a symmetric `A - B` row, and
//!    [`dataset`] mirrors every fight into two labelled rows.
//! 3. [`model`] fits a logistic regression and a gradient-boosted ensemble;
//!    [`training`] picks the better one on a temporal hold-out and
//!    [`artifact`] persists it.
//! 4. [`predictor`] reloads the artifact, rebuilds snapshots from the live
//!    database, gates the matchup by weight class ([`eligibility`]) and
//!    returns a [`prediction::Prediction`] with a method-of-victory split.
//!
//! Separately, [`analysis`] describes fighter styles without predicting
//! anything: archetype clustering and stat relationship mining.

pub mod analysis;
pub mod artifact;
pub mod dataset;
pub mod date;
pub mod division;
pub mod eligibility;
pub mod error;
pub mod evaluation;
pub mod features;
pub mod history;
pub mod method;
pub mod model;
pub mod prediction;
pub mod predictor;
pub mod stats;
pub mod training;

pub use error::{MlError, Result};
