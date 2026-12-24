//! Reads sensors and applies limits on the i9-14900HX.
use crate::config::{self, State};
use crate::limits::*;
use crate::pawnio::{Module, MCHBAR_MODULE, MSR_MODULE};
use crate::voltage;
use std::arch::x86_64::{__cpuid, __cpuid_count, _rdtsc};
use std::ffi::c_void;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThread() -> *mut c_void;
    fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize;
}

const PERF_STATUS: u64 = 0x198;
const PLATFORM_INFO: u64 = 0xCE;
const MPERF: u64 = 0xE7;
const APERF: u64 = 0xE8;
const THERM_STATUS: u64 = 0x19C;
const TEMP_TARGET: u64 = 0x1A2;
const PKG_THERM: u64 = 0x1B1;
const POWER_UNIT: u64 = 0x606;
const POWER_LIMIT: u64 = 0x610;
const PKG_ENERGY: u64 = 0x611;
const CORES_ENERGY: u64 = 0x639;
const LIMIT_REASONS: u64 = 0x64F;
const MMIO_POWER_LIMIT: u64 = 0x59A0;

const TICK: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default)]
pub struct Core {
    pub efficiency: bool,
    pub mhz: f64,
    /// Share of time the core was awake, 0-100.
    pub load: f64,
    pub temp: i64,
    pub volts: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub cores: Vec<Core>,
    pub pkg_temp: i64,
    pub pkg_watts: f64,
    pub core_watts: f64,
    pub reasons: Vec<&'static str>,
    /// The limit this app sets.
    pub main: PowerLimits,
    /// The second limit, managed by Intel/Lenovo software. The lower one wins.
    pub platform: Option<PowerLimits>,
    pub temp_limit: u32,
    pub power_locked: bool,
    pub temp_locked: bool,
    pub rewrites: u32,
    /// Voltage offset in mV, negative when undervolted. Only read while undervolting is allowed.
    pub offset: Option<i32>,
}

impl Sample {
    /// The limits in force, in the order PL1, PL2, tau, temperature.
    pub fn active_limits(&self) -> [String; 4] {
        let watts = |ours: f64, platform: Option<f64>| match platform {
            _ if self.power_locked => format!("{ours:.0} W, locked by firmware"),
            Some(p) if p < ours => format!("{p:.0} W, held by Intel/Lenovo (set to {ours:.0} W)"),
            Some(p) => format!("{ours:.0} W (Intel/Lenovo: {p:.0} W)"),
            None => format!("{ours:.0} W"),
        };
        [
            watts(self.main.pl1, self.platform.map(|p| p.pl1)),
            watts(self.main.pl2, self.platform.map(|p| p.pl2)),
            format!("{:.0} s", self.main.tau),
            format!("{}°C{}", self.temp_limit, if self.temp_locked { ", locked by firmware" } else { "" }),
        ]
    }
}

pub enum Cmd {
    Apply(Limits),
    Restore,
    Keep(bool),
    /// Undervolt by this many mV.
    Undervolt(u32),
    /// Watch the voltage offset; turning this off also removes our undervolt.
    AllowUndervolt(bool),
}

pub enum Event {
    Sample(Sample),
    Applied(Limits),
    Restored,
    Undervolted(u32),
    Error(String),
}

impl voltage::Registers for Module {
    fn read(&self, msr: u64) -> Result<u64, String> {
        self.read_msr(msr)
    }
    fn write(&self, msr: u64, value: u64) -> Result<(), String> {
        self.write_msr(msr, value)
    }
}

pub fn check_model() -> Result<(), String> {
    let mut brand = Vec::new();
    for leaf in 0x8000_0002u32..=0x8000_0004 {
        let r = __cpuid(leaf);
        for v in [r.eax, r.ebx, r.ecx, r.edx] {
            brand.extend(v.to_le_bytes());
        }
    }
    let brand = String::from_utf8_lossy(&brand);
    let brand = brand.trim_matches(['\0', ' ']);
    if brand.contains("i9-14900HX") {
        Ok(())
    } else {
        Err(format!("OxideCPU only supports the i9-14900HX; this is: {brand}"))
    }
}

#[derive(Clone, Copy, Default)]
struct Counters {
    aperf: u64,
    mperf: u64,
    tsc: u64,
}

pub struct Cpu {
    msr: Module,
    mchbar: Option<Module>,
    units: Units,
    base_mhz: f64,
    threads: usize,
    prev: Vec<Counters>,
    prev_energy: (u32, u32, Instant),
    state: State,
    keep: bool,
    /// Limits applied in this session, re-applied while `keep` is on.
    target: Option<Limits>,
    rewrites: u32,
    watch_voltage: bool,
}

impl Cpu {
    pub fn open() -> Result<Self, String> {
        let msr = Module::load(MSR_MODULE)?;
        let units = Units::decode(msr.read_msr(POWER_UNIT)?);
        let base_mhz = (msr.read_msr(PLATFORM_INFO)? >> 8 & 0xFF) as f64 * 100.0;
        let energy = (msr.read_msr(PKG_ENERGY)? as u32, msr.read_msr(CORES_ENERGY)? as u32, Instant::now());
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(64);
        Ok(Cpu {
            msr,
            mchbar: Module::load(MCHBAR_MODULE).ok(),
            units,
            base_mhz,
            threads,
            prev: vec![Counters::default(); threads],
            prev_energy: energy,
            state: config::load_state()?,
            keep: false,
            target: None,
            rewrites: 0,
            watch_voltage: false,
        })
    }

    /// Must run on the thread that owns this Cpu: it moves itself across the cores.
    pub fn sample(&mut self) -> Result<Sample, String> {
        let mut s = Sample::default();
        let temp_raw = self.msr.read_msr(TEMP_TARGET)?;
        let tj = (temp_raw >> 16 & 0xFF) as i64;

        let mut threads = Vec::with_capacity(self.threads);
        let result = (0..self.threads).try_for_each(|i| {
            threads.push(self.sample_thread(i, tj)?);
            Ok::<_, String>(())
        });
        unsafe { SetThreadAffinityMask(GetCurrentThread(), usize::MAX >> (64 - self.threads)) };
        result?;
        s.cores = merge_threads(&threads);

        let (pkg, cores, now) = (self.msr.read_msr(PKG_ENERGY)? as u32, self.msr.read_msr(CORES_ENERGY)? as u32, Instant::now());
        let secs = (now - self.prev_energy.2).as_secs_f64().max(0.001);
        s.pkg_watts = pkg.wrapping_sub(self.prev_energy.0) as f64 * self.units.joule / secs;
        s.core_watts = cores.wrapping_sub(self.prev_energy.1) as f64 * self.units.joule / secs;
        self.prev_energy = (pkg, cores, now);

        s.pkg_temp = tj - (self.msr.read_msr(PKG_THERM)? >> 16 & 0x7F) as i64;
        s.reasons = throttle_reasons(self.msr.read_msr(LIMIT_REASONS)?);
        let power_raw = self.msr.read_msr(POWER_LIMIT)?;
        s.main = decode_power(power_raw, self.units);
        s.power_locked = power_raw & LOCK != 0;
        s.temp_locked = temp_raw & TEMP_LOCK != 0;
        s.platform = self.mchbar.as_ref().and_then(|m| m.read_mmio(MMIO_POWER_LIMIT).ok()).map(|r| decode_power(r, self.units));
        s.temp_limit = decode_temp(temp_raw);
        s.rewrites = self.rewrites;
        if self.watch_voltage {
            s.offset = voltage::read(&self.msr).ok().map(voltage::offset);
        }
        Ok(s)
    }

    fn sample_thread(&mut self, i: usize, tj: i64) -> Result<Core, String> {
        if unsafe { SetThreadAffinityMask(GetCurrentThread(), 1 << i) } == 0 {
            return Err(format!("cannot run on CPU {i}: {}", std::io::Error::last_os_error()));
        }
        let now = Counters { aperf: self.msr.read_msr(APERF)?, mperf: self.msr.read_msr(MPERF)?, tsc: unsafe { _rdtsc() } };
        let old = std::mem::replace(&mut self.prev[i], now);
        let mperf = now.mperf.wrapping_sub(old.mperf) as f64;
        let therm = self.msr.read_msr(THERM_STATUS)?;
        Ok(Core {
            efficiency: __cpuid_count(0x1A, 0).eax >> 24 == 0x20,
            mhz: if mperf > 0.0 { self.base_mhz * now.aperf.wrapping_sub(old.aperf) as f64 / mperf } else { 0.0 },
            load: (100.0 * mperf / now.tsc.wrapping_sub(old.tsc).max(1) as f64).clamp(0.0, 100.0),
            temp: tj - (therm >> 16 & 0x7F) as i64,
            volts: (self.msr.read_msr(PERF_STATUS)? >> 32 & 0xFFFF) as f64 / 8192.0,
        })
    }

    fn write_checked(&self, msr: u64, value: u64) -> Result<(), String> {
        self.msr.write_msr(msr, value)?;
        let got = self.msr.read_msr(msr)?;
        if got != value {
            return Err(format!("register {msr:#x} did not keep the new value (wrote {value:#x}, read {got:#x})"));
        }
        Ok(())
    }

    pub fn apply(&mut self, l: &Limits) -> Result<(), String> {
        l.check()?;
        let (power, temp) = (self.msr.read_msr(POWER_LIMIT)?, self.msr.read_msr(TEMP_TARGET)?);
        if power & LOCK != 0 || temp & TEMP_LOCK != 0 {
            return Err("the firmware has locked these limits until the next reboot".into());
        }
        let (new_power, new_temp) = (encode_power(power, l, self.units), encode_temp(temp, l.temp));
        // Save the way back before changing anything.
        self.state = State {
            power_original: Some(original(power, self.state.power_applied, self.state.power_original)),
            power_applied: Some(new_power),
            temp_original: Some(original(temp, self.state.temp_applied, self.state.temp_original)),
            temp_applied: Some(new_temp),
            ..self.state.clone()
        };
        config::save_state(&self.state)?;
        self.write_checked(POWER_LIMIT, new_power)?;
        self.write_checked(TEMP_TARGET, new_temp)?;
        self.target = Some(*l);
        Ok(())
    }

    fn undervolt(&mut self, mv: u32) -> Result<(), String> {
        voltage::check(mv)?;
        if let Some(reason) = voltage::block_reason() {
            return Err(reason.into());
        }
        let current = voltage::read(&self.msr)?;
        let want = voltage::undervolted(current, mv);
        let previous = self.state.clone();
        self.state.voltage_original = Some(original(current, previous.voltage_applied, previous.voltage_original));
        self.state.voltage_applied = Some(want);
        config::save_state(&self.state)?;
        voltage::set(&self.msr, want).inspect_err(|_| {
            self.state = previous;
            let _ = config::save_state(&self.state);
        })
    }

    fn restore_voltage(&mut self) -> Result<(), String> {
        // If Windows has started blocking this, it took a reboot, which reset the voltage too.
        if let (Some(words), None) = (self.state.voltage_original, voltage::block_reason()) {
            voltage::set(&self.msr, words)?;
        }
        self.state.voltage_original = None;
        self.state.voltage_applied = None;
        config::save_state(&self.state)
    }

    fn allow_undervolt(&mut self, on: bool) -> Result<(), String> {
        self.watch_voltage = on && voltage::block_reason().is_none();
        if on || self.state.voltage_original.is_none() { Ok(()) } else { self.restore_voltage() }
    }

    fn restore(&mut self) -> Result<(), String> {
        if self.state == State::default() {
            return Err("nothing to restore: nothing has been applied".into());
        }
        self.target = None;
        if let (Some(power), Some(temp)) = (self.state.power_original, self.state.temp_original) {
            self.write_checked(POWER_LIMIT, power)?;
            self.write_checked(TEMP_TARGET, temp)?;
        }
        self.state = State { voltage_original: self.state.voltage_original, voltage_applied: self.state.voltage_applied, ..State::default() };
        self.restore_voltage()
    }
    /// Put the applied limits back if something else changed them.
    fn hold(&mut self) -> Result<(), String> {
        let (true, Some(l)) = (self.keep, self.target) else { return Ok(()) };
        let (power, temp) = (self.msr.read_msr(POWER_LIMIT)?, self.msr.read_msr(TEMP_TARGET)?);
        let (want_power, want_temp) = (encode_power(power, &l, self.units), encode_temp(temp, l.temp));
        if power != want_power {
            self.msr.write_msr(POWER_LIMIT, want_power)?;
            self.rewrites += 1;
        }
        if temp != want_temp {
            self.msr.write_msr(TEMP_TARGET, want_temp)?;
            self.rewrites += 1;
        }
        Ok(())
    }

    /// Worker loop: one sample per second, commands handled as they arrive.
    pub fn run(mut self, commands: Receiver<Cmd>, events: Sender<Event>) {
        let mut next = Instant::now() + Duration::from_millis(250);
        let _ = self.sample(); // first reading only sets the baselines
        loop {
            let event = match commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Cmd::Apply(l)) => self.apply(&l).map(|_| Event::Applied(l)),
                Ok(Cmd::Restore) => self.restore().map(|_| Event::Restored),
                Ok(Cmd::Undervolt(mv)) => self.undervolt(mv).map(|_| Event::Undervolted(mv)),
                Ok(Cmd::AllowUndervolt(on)) => match self.allow_undervolt(on) {
                    Ok(()) => continue,
                    Err(e) => Err(e),
                },
                Ok(Cmd::Keep(on)) => {
                    self.keep = on;
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {
                    next = Instant::now() + TICK;
                    self.sample().and_then(|s| self.hold().map(|_| Event::Sample(s)))
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if events.send(event.unwrap_or_else(Event::Error)).is_err() {
                return;
            }
        }
    }
}

/// P-cores expose two threads each (listed first, in pairs); show the busier one.
fn merge_threads(threads: &[Core]) -> Vec<Core> {
    let (p, e): (Vec<Core>, Vec<Core>) = threads.iter().partition(|c| !c.efficiency);
    let per_core = if p.len() > 8 { 2 } else { 1 };
    p.chunks(per_core)
        .map(|pair| *pair.iter().max_by(|a, b| a.load.total_cmp(&b.load)).unwrap())
        .chain(e)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Changes real limits for about 25 s, then restores them. Run elevated:
    /// `cargo test live_write -- --ignored --nocapture`
    #[test]
    #[ignore = "writes CPU limits on real hardware"]
    fn live_write() {
        let want = Limits { pl1: 30, pl2: 45, tau: 1, temp: 85 };
        let mut cpu = Cpu::open().unwrap();
        let power_before = cpu.msr.read_msr(POWER_LIMIT).unwrap();
        println!("before: {power_before:#x}, temp limit {}", decode_temp(cpu.msr.read_msr(TEMP_TARGET).unwrap()));
        let saved_before = cpu.state.clone();

        let checks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cpu.apply(&want).unwrap();
            cpu.keep = true;
            cpu.sample().unwrap();
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                for _ in 0..16 {
                    scope.spawn(|| while !stop.load(Ordering::Relaxed) { std::hint::spin_loop() });
                }
                let r = (0..20).try_for_each(|i| {
                    if i == 10 { stop.store(true, Ordering::Relaxed); }
                    std::thread::sleep(TICK);
                    let s = cpu.sample()?;
                    println!("{:>2}s load={} {:.1} W {}C ours={:.0}/{:.0} platform={:?} temp limit={} {:?} rewrites={}",
                        i + 1, i < 10, s.pkg_watts, s.pkg_temp, s.main.pl1, s.main.pl2, s.platform.map(|p| (p.pl1, p.pl2)), s.temp_limit, s.reasons, s.rewrites);
                    cpu.hold()?;
                    let now = decode_power(cpu.msr.read_msr(POWER_LIMIT)?, cpu.units);
                    assert_eq!((now.pl1, now.pl2, now.tau), (30.0, 45.0, 1.0));
                    Ok::<_, String>(())
                });
                stop.store(true, Ordering::Relaxed);
                r.unwrap();
            });
        }));
        drop(cpu);

        // A fresh instance restores from the saved file, like restarting the app.
        let mut cpu = Cpu::open().unwrap();
        println!("saved: {:x?} (was {saved_before:x?})", cpu.state);
        cpu.restore().unwrap();
        let after = cpu.msr.read_msr(POWER_LIMIT).unwrap();
        println!("after: {after:#x}, temp limit {}", decode_temp(cpu.msr.read_msr(TEMP_TARGET).unwrap()));
        assert_eq!(after, power_before);
        assert!(checks.is_ok(), "limits restored, but a check failed");
    }

    /// Tries -10 mV for a few seconds, then puts the voltage back. It ignores
    /// `voltage::block_reason`, to show what the CPU really answers. Run elevated:
    /// `cargo test live_undervolt -- --ignored --nocapture`
    #[test]
    #[ignore = "writes the CPU voltage on real hardware"]
    fn live_undervolt() {
        const MAILBOX: u64 = 0x150;
        let msr = Module::load(MSR_MODULE).unwrap();
        println!("blocked by Windows: {}", voltage::block_reason().is_some());
        let raw = |what: &str, command: u64| {
            let sent = msr.write_msr(MAILBOX, command);
            std::thread::sleep(Duration::from_millis(5));
            let reply = msr.read_msr(MAILBOX).map(|v| format!("{v:#018x}"));
            println!("{what}: sent {command:#018x} -> {sent:?}, register now {reply:?}");
        };
        println!("register before: {:x?}", msr.read_msr(MAILBOX));
        raw("read cores", 0x8000_0010_0000_0000);
        raw("read cache", 0x8000_0210_0000_0000);

        match voltage::read(&msr) {
            Ok(before) => {
                println!("offset before: {} mV ({before:x?})", voltage::offset(before));
                let result = voltage::set(&msr, voltage::undervolted(before, 10));
                println!("set -10 mV: {result:?}");
                std::thread::sleep(Duration::from_secs(3));
                println!("offset after 3 s: {:?}", voltage::read(&msr).map(voltage::offset));
                println!("put back: {:?}", voltage::set(&msr, before));
                println!("offset at the end: {:?}", voltage::read(&msr).map(voltage::offset));
            }
            Err(e) => {
                println!("cannot read the offset: {e}");
                raw("write cores -10 mV", 0x8000_0011_FEC0_0000);
                raw("read cores", 0x8000_0010_0000_0000);
                raw("write cores 0 mV", 0x8000_0011_0000_0000);
            }
        }
    }
}
