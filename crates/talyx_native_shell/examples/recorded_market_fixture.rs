//! Explicit, non-default disposable native UI example. No production
//! Market credential or CLI option; run only through the Host fixture.
use eframe::egui;
use std::path::Path;
use talyx_native_shell::{
    bridge::Endpoint, recorded_fixture::FixtureConfig, shell::Shell, theme::Theme,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_FIXTURE_HOST")?,
        &std::env::var("TALYX_FIXTURE_ORIGIN")?,
    )?;
    let snapshot = std::env::var("TALYX_FIXTURE_SNAPSHOT")?;
    let path = std::env::var("TALYX_FIXTURE_GRANT_FILE")?;
    let fixture = FixtureConfig::new(Path::new(&path))?;
    let shell = Shell::live_open_recorded_fixture(endpoint, snapshot, fixture);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180., 760.])
            .with_min_inner_size([540., 530.]),
        ..Default::default()
    };
    eframe::run_native(
        "TALYX • Recorded Market Fixture",
        options,
        Box::new(|cc| {
            Theme::Dark.apply(&cc.egui_ctx);
            Ok(Box::new(shell))
        }),
    )?;
    Ok(())
}
