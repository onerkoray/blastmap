//! # blastmap-core
//!
//! The parts of [blastmap](https://github.com/onerkoray/blastmap) that do not
//! touch the network: the snapshot data model, the provider catalogue,
//! attribution of raw DNS/AS/certificate records to providers, and the
//! dependency graph with its blast-radius and concentration analyses.
//!
//! Everything here is deterministic. A snapshot's raw records can be
//! re-attributed with a newer catalogue, and the same snapshot always
//! yields the same blast radius.

pub mod catalog;
pub mod classify;
pub mod diff;
pub mod graph;
pub mod host;
pub mod model;
pub mod report;

pub use catalog::Catalog;
pub use classify::classify;
pub use graph::{Graph, Outage, Radius, Spof};
pub use model::{Dependence, Manifest, Observation, Party, Raw, Service, Subject, Use};
