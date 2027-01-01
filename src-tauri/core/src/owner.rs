//! What the owner reaches from an app of his own, Gideon, that runs as another user of this computer: a socket for that user alone
//! (`door`), the calls over it (`api`) and the shapes they give (`shapes`).
//!
//! It is off until the owner turns it on (`eb-mcp-server service socket on --user _gideon`). Nothing of it is on the TCP port of
//! `/mcp`, and an AI client cannot reach it. docs/OWNER.md says what it guards and what not.

pub mod api;
pub mod away;
pub mod booking;
pub mod door;
pub mod ground;
pub mod imports;
pub mod past;
pub mod right;
pub(crate) mod shapes;
pub mod switch;
pub mod tries;
mod yeses;
