#![windows_subsystem = "windows"]

mod app;
mod theme;

use eframe::egui;
use oxidecpu::{config::Config, cpu, cpu::Event, pawnio, session, session::Session, setup};
use std::ffi::c_void;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const MIN_SIZE: [f32; 2] = [940.0, 660.0];

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(window: *mut c_void, text: *const u16, title: *const u16, flags: u32) -> i32;
}

/// Shows a message box; returns true for Yes.
fn message(text: &str, flags: u32) -> bool {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("OxideCPU").as_ptr(), flags) == 6 }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => interactive(),
        ["--demo"] => demo(),
        // The startup task has nobody to show a message to.
        ["--apply"] => std::process::exit(session::apply_at_boot().is_err() as i32),
        _ => Err("Usage: oxidecpu-gui [--apply | --demo]".into()),
    };
    if let Err(e) = result {
        message(&e, 0x10); // error icon
        std::process::exit(1);
    }
}

fn interactive() -> Result<(), String> {
    cpu::check_model()?;
    if !setup::is_admin() {
        return setup::relaunch_as_admin();
    }
    setup::claim_single_instance()?;
    if !pawnio::driver_available() {
        let ask = "OxideCPU needs the signed PawnIO driver, which is not installed.\n\nInstall the bundled official version now?";
        if !message(ask, 0x24) {
            return Ok(());
        }
        setup::install_driver()?;
    }
    let (session, events, worker) = session::start()?;
    let result = window(session, events);
    // Let a write in progress finish before the process ends.
    let deadline = Instant::now() + Duration::from_secs(2);
    while !worker.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    result
}

/// The window with made-up readings: no driver, no admin rights, nothing applied.
fn demo() -> Result<(), String> {
    let (commands, _ignored) = channel();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for t in 0.. {
            if tx.send(Event::Sample(app::demo_sample(t))).is_err() {
                return;
            }
            if t > 200 {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
    window(Session::new(Config::default(), commands), rx)
}

fn window(session: Session, events: Receiver<Event>) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("OxideCPU").with_inner_size([980.0, 720.0]).with_min_inner_size(MIN_SIZE).with_icon(theme::icon()),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("OxideCPU", options, Box::new(|cc| {
        theme::install(&cc.egui_ctx);
        // Redraw only when there is something new, so watching the CPU doesn't load it.
        let (tx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            for e in events {
                if tx.send(e).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Ok(Box::new(app::App::new(session, rx)))
    })).map_err(|e| format!("Cannot open the window: {e}"))
}
