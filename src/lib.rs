//! Ferrosonic, terminal-based Subsonic music client.
#![warn(clippy::pedantic, clippy::nursery, missing_docs, rust_2018_idioms)]

pub mod app;
pub mod audio;
pub mod cava_user;
pub mod cava_view;
pub mod config;
pub mod daemon;
pub mod error;
pub mod io_util;
pub mod ipc;
pub mod mpris;
pub(crate) mod num;
pub mod proc_util;
pub mod queue_filter;
pub mod secret;
pub mod secret_store;
pub mod subsonic;
pub mod ui;
