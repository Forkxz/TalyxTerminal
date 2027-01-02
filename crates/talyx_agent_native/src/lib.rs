//! Agent-native panel; transport, authentication, module lifecycle and permissions
//! belong to the embedding Shell/Host. All actions are explicit user intents.
pub mod controller;
pub mod view;
pub use controller::*;
pub use view::AgentPane;
