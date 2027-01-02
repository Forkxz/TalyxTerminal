//! Agent-native panel; transport, authentication, module lifecycle and permissions
//! belong to the embedding Shell/Host. All actions are explicit user intents.
pub mod attachment;
pub mod bot_experience;
pub mod controller;
pub use attachment::{AttachmentPickerIntent, PickedAttachmentInfo};
pub use bot_experience::{ExperienceFile, ExperienceMode};
pub mod markdown;
pub mod summary;
pub mod view;
pub use controller::*;
pub use view::AgentPane;
pub mod provider;
pub mod settings;
pub use settings::{
    AgentSettingsPane, Level, SettingsCancellation, SettingsController, SettingsRequest,
    SettingsResponse, SettingsScope, SettingsView,
};
