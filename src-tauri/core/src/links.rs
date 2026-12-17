//! The addresses the app opens in the browser, for every shell.

/// e-Boekhouden's login page, for "Open e-Boekhouden in je browser".
pub use crate::signin::LOGIN_URL;

/// The 1Password CLI's install guide, for the account picker when `op` is missing.
pub const OP_CLI_INSTALL: &str = "https://developer.1password.com/docs/cli/get-started/";
/// EB MCP's own page.
pub const WEBSITE: &str = "https://sherin.dev/eb-mcp/";
/// The source code.
pub const SOURCE: &str = "https://github.com/SherinBloemendaal/eboekhouden-mcp";
/// A new issue, for "Meld een probleem".
pub const ISSUES: &str = "https://github.com/SherinBloemendaal/eboekhouden-mcp/issues/new";
