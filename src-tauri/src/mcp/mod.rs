//! MCP access to Intertext (`intertext.exe --mcp`) and the live control link used by it.

pub mod control;
pub mod ops;
mod server;

pub use server::run;
