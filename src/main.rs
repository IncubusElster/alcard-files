// SPDX-License-Identifier: GPL-3.0-or-later
mod browser;
mod pane;
mod picker;
mod render;
mod share;
mod storage;
mod transfer;
mod window;

fn main() -> browser::Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--help" || a == "-h") {
        println!("alcard-files [DIRECTORY]");
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--portal-dialog-v1" {
        return window::run(
            None,
            Some(serde_json::from_reader(std::io::stdin().lock())?),
        );
    }
    if args.len() > 1 {
        return Err("Usage: alcard-files [DIRECTORY]".into());
    }
    let initial = args.first().map(std::fs::canonicalize).transpose()?;
    window::run(initial.as_deref(), None)
}

#[cfg(test)]
mod tests;
