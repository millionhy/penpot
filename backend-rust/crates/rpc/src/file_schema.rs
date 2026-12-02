//! Re-export of the shared file schema checks.
//!
//! The checks live in the `fileschema` crate so that file data validation
//! and change validation can share one implementation.

pub use fileschema::{schema_invalid, validate_file_data, validate_file_metadata};
