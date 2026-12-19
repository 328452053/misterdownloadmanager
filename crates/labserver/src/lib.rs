//! labserver: an HTTP Range server with a request log and fault injection.
//! Used in-process by Mister Download Manager's tests and standalone for the behaviour lab (notes/BEHAVIOR-LAB.md).

pub mod content;
pub mod debrid;
pub mod debrid_torrents;
pub mod drive;
pub mod faults;
mod feeds;
pub mod ftp;
mod github;
pub mod growth;
mod h264;
/// An HTTP proxy that records every request (#2730).
pub mod httpproxy;
/// A fake Hugging Face and GitHub API (#1772).
pub mod hub;
pub mod lulustream;
pub mod mediafire;
mod pages;
pub mod rapidgator;
mod server;
pub mod socks;
mod streams;
pub mod tree;
pub mod wetransfer;
pub mod zip;

pub use faults::Faults;
pub use server::{Cert, Config, HELP, Held, LabServer, LogEntry, LogSink, SlotHold};
