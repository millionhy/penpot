//! Binfile (`.penpot` archive) support.
//!
//! `app.binfile.v3` writes every entry as JSON. The values come from the
//! decoded file data, so they are transit [`transit::Value`] instances: maps
//! keep keyword keys, sets stay sets and instants stay millisecond values.
//! This crate turns those values into the JSON documents the archive carries.

pub mod json;

pub use json::{camel_key, to_json, JsonError};
