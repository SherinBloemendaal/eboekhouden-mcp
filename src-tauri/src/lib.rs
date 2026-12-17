//! EB MCP's menu-bar app: Tauri around `eb-mcp-core`, which holds everything that needs no window (sign-in,
//! the e-Boekhouden API, the MCP tools, the approval queue and the request log). The headless
//! `eb-mcp-server` binary runs that core alone.

// The core's modules under their old paths, so `crate::state` and the like keep working in the shell.
#[cfg(feature = "app")]
pub(crate) use eb_mcp_core::{
    accounts, approvals, connect, creds, ebapi, logstore, mcp, reqlog, secrets, settings, signin,
    state, statement, tools,
};

#[cfg(feature = "app")]
mod app;
#[cfg(feature = "app")]
mod glass;
#[cfg(feature = "app")]
mod tray;
#[cfg(feature = "app")]
mod updates;

#[cfg(feature = "app")]
pub use app::run;
