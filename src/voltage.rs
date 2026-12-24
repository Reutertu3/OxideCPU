//! CPU undervolting through the overclocking mailbox (MSR 0x150).
//!
//! Intel does not document this register. The format follows intel-undervolt and
//! linux-intel-undervolt, which agree with each other but were written for older chips.
//! So every write is read back, and a write that does not stick is undone.
use std::arch::x86_64::__cpuid;
use std::time::{Duration, Instant};

pub const MAX_UNDERVOLT: u32 = 150; // mV

const MAILBOX: u64 = 0x150;
const BUSY: u64 = 1 << 63;
const READ: u64 = 0x10 << 32;
const WRITE: u64 = 0x11 << 32;
/// Cores and cache share a supply and the higher voltage wins, so both get the same offset.
const PLANES: [u64; 2] = [0, 2];
/// The offset is the top 11 bits, signed, in 1/1024 V. The rest belongs to other settings.
const OTHER_BITS: u32 = (1 << 21) - 1;

/// The mailbox data of both planes.
pub type Words = [u32; 2];

pub trait Registers {
    fn read(&self, msr: u64) -> Result<u64, String>;
    fn write(&self, msr: u64, value: u64) -> Result<(), String>;
}

/// Why undervolting cannot work right now, if Windows is what blocks it.
pub fn block_reason() -> Option<&'static str> {
    // Under Windows' own hypervisor, voltage commands are filtered. Don't even try.
    (__cpuid(1).ecx >> 31 & 1 == 1)
        .then_some("Windows blocks voltage control while Memory Integrity or another virtualization feature (Hyper-V, WSL, Sandbox) is on.")
}

pub fn check(mv: u32) -> Result<(), String> {
    if mv > MAX_UNDERVOLT {
        return Err(format!("Undervolt must be 0-{MAX_UNDERVOLT} mV"));
    }
    Ok(())
}

fn field(word: u32) -> u32 {
    word & !OTHER_BITS
}

fn with_offset(word: u32, mv: u32) -> u32 {
    let steps = (mv as f64 * 1.024).round() as i32;
    ((-steps) << 21) as u32 | word & OTHER_BITS
}

/// The offset in force in mV; negative is an undervolt. The higher plane decides.
pub fn offset(words: Words) -> i32 {
    words.iter().map(|w| ((*w as i32 >> 21) as f64 / 1.024).round() as i32).max().unwrap()
}

pub fn undervolted(words: Words, mv: u32) -> Words {
    words.map(|w| with_offset(w, mv))
}

fn wait_idle(r: &impl Registers) -> Result<u64, String> {
    let start = Instant::now();
    loop {
        let raw = r.read(MAILBOX)?;
        if raw & BUSY == 0 {
            return Ok(raw);
        }
        if start.elapsed() > Duration::from_millis(20) {
            return Err("the CPU's voltage control did not answer".into());
        }
        std::thread::yield_now();
    }
}

fn command(r: &impl Registers, plane: u64, kind: u64, word: u32) -> Result<u32, String> {
    wait_idle(r)?;
    r.write(MAILBOX, BUSY | plane << 40 | kind | word as u64)?;
    let raw = wait_idle(r)?;
    match raw >> 32 & 0xFF {
        0 => Ok(raw as u32),
        code => Err(format!("the CPU refused the voltage command (code {code}); the BIOS probably locks it")),
    }
}

pub fn read(r: &impl Registers) -> Result<Words, String> {
    Ok([command(r, PLANES[0], READ, 0)?, command(r, PLANES[1], READ, 0)?])
}

/// Set both planes, or neither.
pub fn set(r: &impl Registers, want: Words) -> Result<(), String> {
    let before = read(r)?;
    let result = PLANES.iter().zip(want).try_for_each(|(plane, word)| {
        command(r, *plane, WRITE, word)?;
        if field(command(r, *plane, READ, 0)?) != field(word) {
            return Err("the CPU ignored the new voltage; the BIOS probably locks it".into());
        }
        Ok(())
    });
    let Err(error) = result else { return Ok(()) };
    for (plane, word) in PLANES.iter().zip(before) {
        let _ = command(r, *plane, WRITE, word);
    }
    match read(r) {
        Ok(now) if now.map(field) == before.map(field) => Err(error),
        _ => Err(format!("{error}. The previous voltage could not be confirmed, so restart the laptop to reset it")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Fake {
        planes: RefCell<[u32; 3]>,
        reply: Cell<u64>,
        refuses: Option<usize>,
        ignores: Option<usize>,
        hangs: bool,
    }

    impl Registers for Fake {
        fn read(&self, msr: u64) -> Result<u64, String> {
            assert_eq!(msr, MAILBOX);
            Ok(self.reply.get())
        }
        fn write(&self, msr: u64, value: u64) -> Result<(), String> {
            assert_eq!((msr, value >> 63), (MAILBOX, 1));
            let plane = (value >> 40 & 0xFF) as usize;
            let mut status = 0;
            if value >> 32 & 0xFF == 0x11 {
                if self.refuses == Some(plane) {
                    status = 1;
                } else if self.ignores != Some(plane) {
                    self.planes.borrow_mut()[plane] = value as u32;
                }
            } else {
                assert_eq!(value >> 32 & 0xFF, 0x10);
            }
            let busy = if self.hangs { BUSY } else { 0 };
            self.reply.set(busy | status << 32 | self.planes.borrow()[plane] as u64);
            Ok(())
        }
    }

    #[test]
    fn matches_published_examples() {
        // linux-intel-undervolt: -50 mV is F9A00000, -125 mV is F0000000
        assert_eq!(with_offset(0, 50), 0xF9A0_0000);
        assert_eq!(with_offset(0, 125), 0xF000_0000);
        assert_eq!(with_offset(0, 0), 0);
        for mv in 0..=MAX_UNDERVOLT {
            assert_eq!(offset(undervolted([0; 2], mv)), -(mv as i32));
        }
    }

    #[test]
    fn sets_cores_and_cache_and_keeps_other_bits() {
        let cpu = Fake { planes: RefCell::new([0x3A, 0x77, 0x32]), ..Fake::default() };
        let before = read(&cpu).unwrap();
        set(&cpu, undervolted(before, 80)).unwrap();
        assert_eq!(offset(read(&cpu).unwrap()), -80);
        let now = *cpu.planes.borrow();
        assert_eq!((now[0] & OTHER_BITS, now[1], now[2] & OTHER_BITS), (0x3A, 0x77, 0x32));
    }

    #[test]
    fn failure_leaves_the_voltage_as_it_was() {
        let start = [with_offset(0, 20), 0, with_offset(0, 20)];
        for cpu in [
            Fake { refuses: Some(0), planes: RefCell::new(start), ..Fake::default() },
            Fake { refuses: Some(2), planes: RefCell::new(start), ..Fake::default() },
            Fake { ignores: Some(2), planes: RefCell::new(start), ..Fake::default() },
        ] {
            let error = set(&cpu, undervolted([0; 2], 100)).unwrap_err();
            assert!(error.contains("BIOS") && !error.contains("restart"), "{error}");
            assert_eq!(*cpu.planes.borrow(), start);
        }
    }

    #[test]
    fn a_silent_mailbox_is_an_error() {
        let cpu = Fake { hangs: true, ..Fake::default() };
        assert!(read(&cpu).is_err());
    }

    #[test]
    fn mixed_planes_report_the_higher_voltage() {
        assert_eq!(offset([with_offset(0, 100), with_offset(0, 30)]), -30);
        assert!(check(150).is_ok() && check(151).is_err());
    }
}
