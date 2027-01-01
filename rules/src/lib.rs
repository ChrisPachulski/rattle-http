//! The decisions of rattle_http that need no socket and no runtime: which route a path picks, which handler a
//! method picks, whether a connection goes on after a response, and whether a client speaks HTTP/2.
//!
//! With Rattle this is a crate of its own, which is proved. With cargo it is a module of rattle_http, and the files in
//! `plain/` take the place of the `.rt` ones.

#[cfg(all(target_os = "linux", target_env = ""))]
mod answer;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/answer.rs"]
mod answer;
#[cfg(all(target_os = "linux", target_env = ""))]
mod method;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/method.rs"]
mod method;
#[cfg(all(target_os = "linux", target_env = ""))]
mod table;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/table.rs"]
mod table;

pub use answer::{Answer, Lacks, persistence, starts_http2};
pub use method::choose;
pub use table::{PARAMETER, Table, WILDCARD};
/// What a table is made of, for contracts.
#[allow(unused_imports)]
pub use table::Route;
