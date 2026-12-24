//! `--demo`: the interface with made-up readings. No driver, no admin rights, nothing applied.
use crate::config::Config;
use crate::cpu::{Core, Event, Sample};
use crate::limits::PowerLimits;
use crate::session::Session;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub fn start() -> (Session, Receiver<Event>) {
    let (commands, _ignored) = channel();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for t in 0.. {
            if tx.send(Event::Sample(demo_sample(t))).is_err() {
                return;
            }
            // Fill the history graphs first, then tick like the real sensors.
            if t > 300 {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
    (Session::new(Config::default(), commands), rx)
}

/// Plausible readings for looking at the window without touching the CPU.
pub fn demo_sample(t: usize) -> Sample {
    let wave = |speed: f64, shift: usize| ((t as f64 * speed + shift as f64 * 1.7).sin() + 1.0) / 2.0;
    let limits = |pl1, pl2| PowerLimits { pl1, pl2, tau: 56.0 };
    Sample {
        cores: (0..24).map(|i| Core {
            efficiency: i >= 8,
            mhz: if i < 8 { 2600.0 + 2500.0 * wave(0.2, i) } else { 1800.0 + 2000.0 * wave(0.15, i) },
            load: 100.0 * wave(0.17, i),
            temp: 68 + (24.0 * wave(0.1, i)) as i64,
            volts: 1.21,
        }).collect(),
        pkg_temp: 72 + (18.0 * wave(0.03, 0)) as i64,
        pkg_watts: 24.0 + 18.0 * wave(0.05, 1),
        core_watts: 15.0 + 14.0 * wave(0.05, 1),
        reasons: vec!["PL1"],
        main: limits(130.0, 170.0),
        platform: Some(limits(if t / 90 % 2 == 0 { 60.0 } else { 45.0 }, 60.0)),
        temp_limit: 90,
        graphics_watts: Some(1.2 + wave(0.09, 2)),
        ring_mhz: Some(3400.0 + (12.0 * wave(0.07, 3)).round() * 100.0),
        ..Sample::default()
    }
}
