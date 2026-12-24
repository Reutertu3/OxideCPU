//! What both apps do with the user's choices: profiles, applying, startup.
use crate::config::{self, Config};
use crate::cpu::{self, Cmd, Cpu, Event};
use crate::limits::Limits;
use crate::{pawnio, setup, voltage};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

pub struct Session {
    pub config: Config,
    /// Limits applied since the app opened.
    pub applied: Option<Limits>,
    /// Why undervolting cannot work right now, if Windows blocks it.
    pub voltage_block: Option<&'static str>,
    commands: Sender<Cmd>,
}

/// Open the CPU and start its worker thread. The worker ends when the Session is dropped.
pub fn start() -> Result<(Session, Receiver<Event>, JoinHandle<()>), String> {
    let config = config::load_config()?;
    let cpu = Cpu::open()?;
    let (cmd_tx, cmd_rx) = channel();
    let (event_tx, event_rx) = channel();
    let worker = std::thread::spawn(move || cpu.run(cmd_rx, event_tx));
    Ok((Session::new(config, cmd_tx), event_rx, worker))
}

impl Session {
    pub fn new(config: Config, commands: Sender<Cmd>) -> Self {
        let _ = commands.send(Cmd::Keep(config.keep_applied));
        let voltage_block = voltage::block_reason();
        if config.undervolt_allowed && voltage_block.is_none() {
            let _ = commands.send(Cmd::AllowUndervolt(true));
        }
        Session { config, applied: None, voltage_block, commands }
    }

    pub fn profile_limits(&self) -> Limits {
        self.config.profiles[self.config.selected].limits
    }

    pub fn apply(&self, l: Limits) {
        let _ = self.commands.send(Cmd::Apply(l));
    }

    pub fn restore(&self) {
        let _ = self.commands.send(Cmd::Restore);
    }

    /// Record a confirmed write; startup limits follow what the user applies.
    pub fn on_applied(&mut self, l: Limits) -> Result<String, String> {
        self.applied = Some(l);
        if self.config.at_boot.is_none() {
            return Ok("Applied and read back.".into());
        }
        self.config.at_boot = Some(l);
        config::save_config(&self.config).map(|_| "Applied; also updated for startup.".into())
    }

    pub fn on_restored(&mut self) -> Result<String, String> {
        self.applied = None;
        Ok("Original limits restored.".into())
    }

    /// Undervolting is turned on and can work.
    pub fn undervolting(&self) -> bool {
        self.config.undervolt_allowed && self.voltage_block.is_none()
    }

    pub fn toggle_undervolt(&mut self) -> Result<String, String> {
        let on = !self.config.undervolt_allowed;
        if let (true, Some(reason)) = (on, self.voltage_block) {
            return Err(reason.into());
        }
        self.config.undervolt_allowed = on;
        let _ = self.commands.send(Cmd::AllowUndervolt(on));
        config::save_config(&self.config).map(|_| {
            if on { "Undervolting is on. Nothing changes until you apply an offset." } else { "Undervolting is off and any undervolt is removed." }.into()
        })
    }

    pub fn undervolt(&self, mv: u32) {
        if self.undervolting() {
            let _ = self.commands.send(Cmd::Undervolt(mv));
        }
    }

    pub fn on_undervolted(&mut self, mv: u32) -> Result<String, String> {
        self.config.undervolt = mv;
        config::save_config(&self.config).map(|_| match mv {
            0 => "Undervolt removed.".into(),
            _ => format!("Undervolted by {mv} mV until you restart."),
        })
    }

    pub fn save_profile(&mut self, l: Limits) -> Result<String, String> {
        let p = &mut self.config.profiles[self.config.selected];
        p.limits = l;
        let done = format!("Saved to {}.", p.name);
        config::save_config(&self.config).map(|_| done)
    }

    pub fn toggle_keep(&mut self) -> Result<String, String> {
        self.config.keep_applied ^= true;
        let _ = self.commands.send(Cmd::Keep(self.config.keep_applied));
        config::save_config(&self.config).map(|_| {
            if self.config.keep_applied { "Your limits are kept while OxideCPU is open." } else { "Other software can change the limits again." }.into()
        })
    }

    pub fn toggle_boot(&mut self) -> Result<String, String> {
        if self.config.at_boot.is_some() {
            setup::disable_boot_task()?;
            self.config.at_boot = None;
            config::save_config(&self.config)?;
            return Ok("Limits will reset on reboot.".into());
        }
        let l = self.applied.ok_or("Apply limits first, then turn on startup.")?;
        setup::enable_boot_task()?;
        self.config.at_boot = Some(l);
        config::save_config(&self.config)?;
        Ok("The applied limits will be set once at each startup.".into())
    }
}

/// `--apply`: what the startup task runs.
pub fn apply_at_boot() -> Result<(), String> {
    cpu::check_model()?;
    let limits = config::load_config()?.at_boot.ok_or("no startup limits are saved")?;
    // The driver may still be starting this early in the boot.
    for _ in 0..60 {
        if pawnio::driver_available() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Cpu::open()?.apply(&limits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_needs_applied_limits() {
        let (tx, _rx) = channel();
        assert!(Session::new(Config::default(), tx).toggle_boot().is_err());
    }

    #[test]
    fn undervolting_needs_permission_and_an_unblocked_cpu() {
        let (tx, rx) = channel();
        let mut s = Session::new(Config::default(), tx);
        let _ = rx.recv();
        s.voltage_block = None;
        s.undervolt(50); // not turned on
        s.config.undervolt_allowed = true;
        s.voltage_block = Some("blocked");
        s.undervolt(50);
        s.config.undervolt_allowed = false;
        assert_eq!(s.toggle_undervolt(), Err("blocked".into()));
        assert!(rx.try_recv().is_err());
        s.voltage_block = None;
        s.config.undervolt_allowed = true;
        s.undervolt(50);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Undervolt(50))));
    }

    #[test]
    fn applying_without_startup_saves_nothing() {
        let (tx, _rx) = channel();
        let mut s = Session::new(Config::default(), tx);
        let l = s.profile_limits();
        s.on_applied(l).unwrap();
        assert_eq!((s.applied, s.config.at_boot), (Some(l), None));
        s.on_restored().unwrap();
        assert_eq!(s.applied, None);
    }
}
