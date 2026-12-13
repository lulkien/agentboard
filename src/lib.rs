//! Shared task board for a team of CLI agents: domain rules, an embedded LMDB
//! store, a CLI and an MCP server on one board.

pub mod cli;
pub mod daemon;
pub mod domain;
pub mod mcp_stdio;
pub mod render;
pub mod routes;
pub mod server;

pub mod store;
