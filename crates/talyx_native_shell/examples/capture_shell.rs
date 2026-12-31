#[cfg(target_os = "linux")]
mod renderer;
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
    use std::{path::PathBuf, time::Duration};
    use talyx_native_shell::{bridge::Endpoint, shell::Shell, theme::Theme};
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir)?;
    let mut shell = match args.next() {
        Some(host) => Shell::live(Endpoint::new(
            &host,
            &args.next().ok_or("Expected origin")?,
        )?),
        None => Shell::offline(),
    };
    let ctx = egui::Context::default();
    Theme::Dark.apply(&ctx);
    let (w, h) = (1180, 760);
    let mut capture = renderer::Capture::new(w, h)?;
    let mut frame = |events: Vec<Event>| {
        let output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(w as f32, h as f32),
                )),
                events,
                ..Default::default()
            },
            |ui| shell.render(ui),
        );
        capture.paint(&ctx, output);
    };
    for _ in 0..25 {
        frame(vec![]);
        std::thread::sleep(Duration::from_millis(80));
    }
    drop(frame);
    capture.png(&dir.join("talyx-native-home.png"))?;
    // Actual pointer input on rendered Workspaces top bar tab.
    let pos = Pos2::new(123.0, 20.0);
    let output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(w as f32, h as f32),
            )),
            events: vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ui| shell.render(ui),
    );
    capture.paint(&ctx, output);
    let output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(w as f32, h as f32),
            )),
            events: vec![
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerGone,
            ],
            ..Default::default()
        },
        |ui| shell.render(ui),
    );
    capture.paint(&ctx, output);
    for _ in 0..3 {
        let output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(w as f32, h as f32),
                )),
                ..Default::default()
            },
            |ui| shell.render(ui),
        );
        capture.paint(&ctx, output);
    }
    capture.png(&dir.join("talyx-native-workspaces.png"))?;
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Linux Mesa EGL only");
}
