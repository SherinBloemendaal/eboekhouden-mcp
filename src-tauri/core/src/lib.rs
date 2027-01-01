//! EB MCP's core, without a window: sign-in, the e-Boekhouden API, the MCP tools, the approval queue, the
//! request log and the client configs. The Mac app (`macos/`, through `eb-mcp-ffi`) puts its windows around it, and
//! `eb-mcp-server` (`server.rs`) runs it headless, behind an MCP gateway. What a window shows goes out on
//! `state::AppState::events`, a broadcast channel each shell subscribes to.

// First, for its macro `ours!`.
#[macro_use]
pub mod words;

pub mod accounts;
pub mod admin;
pub mod again;
pub mod answer;
pub mod approvals;
pub mod background;
pub mod cents;
pub mod clock;
pub mod connect;
pub mod creds;
pub mod ebapi;
pub mod envfile;
pub mod facts;
pub mod hidden;
#[cfg(test)]
mod hostile;
pub mod hub;
pub mod imported;
pub mod kaart;
pub mod lenient;
pub mod links;
pub mod listed;
pub mod lock;
pub mod logstore;
pub mod mail_text;
pub mod mcp;
pub mod menubar;
pub mod outside;
pub mod owner;
pub mod proposals;
pub mod question;
pub mod readable;
pub mod reqlog;
pub mod secrets;
pub mod sepa;
pub mod server;
pub mod service;
pub mod settings;
pub mod signin;
pub mod state;
pub mod statement;
pub mod tools;
pub mod until;
pub mod upload;
pub mod within;
pub mod write;
pub mod yes;
