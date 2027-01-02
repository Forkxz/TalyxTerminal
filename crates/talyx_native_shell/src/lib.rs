pub mod bridge;
pub mod model;
mod participant_inventory;
pub mod shell;
pub mod theme;

pub mod dock;

pub mod registry;

pub mod chart_canvas;

pub mod save_lifecycle;

#[cfg(feature = "fixture-recorded-market")]
pub mod recorded_fixture;

#[cfg(feature = "fixture-native-editor")]
pub mod fixture_workspace;

#[cfg(feature = "fixture-native-editor")]
mod fixture_market_preview;

#[cfg(feature = "fixture-quant-preview")]
mod fixture_quant_preview;

#[cfg(any(
    feature = "fixture-quant-preview",
    feature = "fixture-agent-preview",
    feature = "fixture-developer-preview"
))]
mod scoped_metadata_preview;

#[cfg(feature = "fixture-agent-preview")]
mod fixture_agent_preview;

#[cfg(feature = "fixture-developer-preview")]
mod fixture_developer_preview;

#[cfg(feature = "fixture-native-plugins")]
pub mod product_workspace;
