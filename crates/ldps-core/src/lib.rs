//! LDraw Part Studio core.
//!
//! - [`model`]: lossless document model; the text is the source of truth.
//! - [`decimal`]: exact decimal numbers, so rounding never suffers float error.
//! - [`round`]: rounding coordinates and matrices.
//! - [`check`]: part checks with fixes expressed as text edits.
//! - [`problems`]: grouping problems, quick fixes, problem info as text.
//! - [`header`]: the official header.
//! - [`head`]: the conditional lines of a minifig head.
//! - [`clipboard`]: lines to and from the system clipboard.
//! - [`tracker`]: the Parts Tracker's submission rules.
//! - [`overlap`], [`tjunction`]: overlapping coplanar faces and T-junctions.
//! - [`files`]: files in folders and inside zips.
//! - [`library`], [`colours`]: the parts library on disk and LDConfig colours.

pub mod check;
pub mod clipboard;
pub mod colours;
pub mod construct;
pub mod decimal;
pub mod disk;
pub mod edit;
pub mod files;
pub mod flatten;
pub mod flipedge;
pub mod geometry;
pub mod head;
pub mod header;
pub mod header_edit;
pub mod import;
pub mod library;
pub mod merge;
pub mod mesh;
pub mod meshops;
pub mod model;
pub mod overlap;
pub mod pinpoint;
pub mod primfind;
pub mod primitives;
pub mod problems;
pub mod refcheck;
pub mod round;
pub mod subdiv;
pub mod tjunction;
pub mod tools;
pub mod topo;
pub mod tracker;

pub use check::{CheckConfig, Context, Issue, Severity, check};
pub use decimal::Dec;
pub use library::Library;
pub use model::{Document, Kind, Line, TextEdit};
pub use round::Precision;
