//! Read-only decision subprocess. No path arguments or user data access.
use std::io::{self, Read, Write};
use talyx_workspace_recovery::{MAX_REQUEST, decide_bytes};

fn run() -> Result<(), &'static str> {
    if std::env::args_os().len() != 1 {
        return Err("No arguments accepted");
    }
    let mut raw = Vec::new();
    io::stdin()
        .take((MAX_REQUEST + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| "Cannot read recovery request")?;
    let response = decide_bytes(&raw)?;
    let output = serde_json::to_vec(&response).map_err(|_| "Cannot encode recovery response")?;
    io::stdout()
        .lock()
        .write_all(&output)
        .map_err(|_| "Cannot write recovery response")?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Recovery decision refused: {error}");
            std::process::ExitCode::from(2)
        }
    }
}
