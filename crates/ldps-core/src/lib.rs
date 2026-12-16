//! LDraw Part Studio core.
//!
//! - [`model`]: lossless document model; the text is the source of truth.
//! - [`decimal`]: exact decimal numbers, so rounding never suffers float error.
//! - [`round`]: rounding coordinates and matrices.
//! - [`check`]: part checks with fixes expressed as text edits.
//! - [`header`]: the official header.
//! - [`tracker`]: the Parts Tracker's submission rules.
//! - [`overlap`], [`tjunction`]: overlapping coplanar faces and T-junctions.
//! - [`library`], [`colours`]: the parts library on disk and LDConfig colours.

pub mod check;
pub mod colours;
pub mod construct;
pub mod decimal;
pub mod edit;
pub mod geometry;
pub mod header;
pub mod header_edit;
pub mod import;
pub mod library;
pub mod mesh;
pub mod meshops;
pub mod model;
pub mod overlap;
pub mod primfind;
pub mod primitives;
pub mod round;
pub mod tjunction;
pub mod tools;
pub mod topo;
pub mod tracker;

pub use check::{CheckConfig, Context, Issue, Severity, check};
pub use decimal::Dec;
pub use library::Library;
pub use model::{Document, Kind, Line, TextEdit};
pub use round::Precision;
