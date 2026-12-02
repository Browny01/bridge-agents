//! Bridge Native: a local-first agent runtime. See docs/native/architecture.md.

pub mod approvals;
pub mod atspi;
pub mod auth;
pub mod browser;
pub mod cdp;
pub mod cells;
pub mod checkpoint;
pub mod config;
pub mod context;
pub mod desktop;
pub mod engine;
pub mod files;
pub mod gate;
pub mod governor;
pub mod host;
pub mod import;
pub mod journal;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod macos;
pub mod mcp;
pub mod mcp_auth;
pub mod memory;
pub mod model;
pub mod policy;
pub mod rfb;
pub mod routines;
pub mod sandbox;
pub mod schedule;
pub mod scheduler;
pub mod screen;
pub mod secrets;
pub mod server;
pub mod service;
pub mod skills;
#[cfg(target_os = "linux")]
pub mod x11;
