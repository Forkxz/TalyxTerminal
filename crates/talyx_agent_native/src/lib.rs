//! Agent-native panel; transport, authentication, module lifecycle and permissions
//! belong to the embedding Shell/Host. All actions are explicit user intents.
pub mod controller;
pub mod markdown;
pub mod view;
pub use controller::*;
pub use view::AgentPane;
pub mod settings;
pub use settings::{
    AgentSettingsPane, Level, SettingsController, SettingsRequest, SettingsResponse, SettingsScope,
    SettingsView,
};
