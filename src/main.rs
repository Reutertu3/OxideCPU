mod config;
mod cpu;
mod limits;
mod pawnio;
mod setup;
mod ui;

use std::sync::mpsc::channel;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => interactive(),
        ["--apply"] => apply_at_boot(),
        ["--status", file] => status(file),
        _ => Err("usage: oxidecpu [--apply | --status FILE]".into()),
    };
    if let Err(e) = result {
        eprintln!("OxideCPU: {e}");
        if args.is_empty() {
            // The admin window closes with us, so give time to read the error.
            eprintln!("Press Enter to close.");
            let _ = std::io::stdin().read_line(&mut String::new());
        }
        std::process::exit(1);
    }
}

fn interactive() -> Result<(), String> {
    cpu::check_model()?;
    if !setup::is_admin() {
        return setup::relaunch_as_admin();
    }
    setup::ensure_driver()?;
    let config = config::load_config()?;
    let cpu = cpu::Cpu::open()?;
    let (cmd_tx, cmd_rx) = channel();
    let (event_tx, event_rx) = channel();
    let worker = std::thread::spawn(move || cpu.run(cmd_rx, event_tx));
    let mut terminal = ratatui::init();
    let result = ui::App::new(config, cmd_tx).run(&mut terminal, event_rx);
    ratatui::restore();
    let _ = worker.join(); // finish any write in progress
    result
}

fn apply_at_boot() -> Result<(), String> {
    cpu::check_model()?;
    let limits = config::load_config()?.at_boot.ok_or("no startup limits are saved")?;
    // The driver may still be starting this early in the boot.
    for _ in 0..60 {
        if pawnio::driver_available() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    cpu::Cpu::open()?.apply(&limits)
}

fn status(file: &str) -> Result<(), String> {
    cpu::check_model()?;
    let mut cpu = cpu::Cpu::open()?;
    cpu.sample()?;
    std::thread::sleep(Duration::from_secs(1));
    let sample = cpu.sample()?;
    std::fs::write(file, format!("{sample:#?}\n")).map_err(|e| format!("{file}: {e}"))
}
