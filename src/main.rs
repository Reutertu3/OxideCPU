mod ui;

use oxidecpu::cpu::Event;
use oxidecpu::session::Session;
use oxidecpu::{cpu, demo, pawnio, session, setup};
use std::sync::mpsc::Receiver;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => interactive(),
        ["--demo"] => {
            let (session, events) = demo::start();
            show(session, events)
        }
        ["--apply"] => session::apply_at_boot(),
        ["--status", file] => status(file),
        _ => Err("usage: oxidecpu [--demo | --apply | --status FILE]".into()),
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
    setup::claim_single_instance()?;
    ensure_driver()?;
    let (session, events, worker) = session::start()?;
    let result = show(session, events);
    let _ = worker.join(); // finish any write in progress
    result
}

fn show(session: Session, events: Receiver<Event>) -> Result<(), String> {
    let mut terminal = ratatui::init();
    let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::terminal::SetTitle("OxideCPU"));
    let result = ui::App::new(session).run(&mut terminal, events);
    ratatui::restore();
    result
}

fn ensure_driver() -> Result<(), String> {
    if pawnio::driver_available() {
        return Ok(());
    }
    println!("OxideCPU needs the signed PawnIO driver, which is not installed.\nInstall the bundled official version now? [y/N] ");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        return Err("the PawnIO driver is required".into());
    }
    setup::install_driver()
}

fn status(file: &str) -> Result<(), String> {
    cpu::check_model()?;
    let mut cpu = cpu::Cpu::open()?;
    cpu.sample()?;
    std::thread::sleep(Duration::from_secs(1));
    let sample = cpu.sample()?;
    std::fs::write(file, format!("{sample:#?}\n")).map_err(|e| format!("{file}: {e}"))
}
