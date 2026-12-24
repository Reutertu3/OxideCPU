//! Limit values, their safe ranges, and their register encoding. No hardware access.
use serde::{Deserialize, Serialize};

pub const TAUS: [u32; 8] = [1, 2, 4, 8, 16, 28, 40, 56];
pub const MIN_WATTS: u32 = 10;
pub const MAX_PL1: u32 = 157; // i9-14900HX maximum turbo power
pub const MAX_PL2: u32 = 170; // this laptop's firmware default
pub const MIN_TEMP: u32 = 60;
pub const TJ_MAX: u32 = 100;

pub const LOCK: u64 = 1 << 63;
pub const TEMP_LOCK: u64 = 1 << 31;
const PL_FIELDS: u64 = 0x00FE_FFFF | (0xFFFF << 32); // PL1, enable, tau; PL2, enable

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub pl1: u32,
    pub pl2: u32,
    pub tau: u32,
    pub temp: u32,
}

impl Limits {
    pub fn check(&self) -> Result<(), String> {
        if !(MIN_WATTS..=MAX_PL1).contains(&self.pl1) {
            return Err(format!("PL1 must be {MIN_WATTS}-{MAX_PL1} W"));
        }
        if !(self.pl1..=MAX_PL2).contains(&self.pl2) {
            return Err(format!("PL2 must be between PL1 and {MAX_PL2} W"));
        }
        if !TAUS.contains(&self.tau) {
            return Err(format!("Tau must be one of {TAUS:?} s"));
        }
        if !(MIN_TEMP..=TJ_MAX).contains(&self.temp) {
            return Err(format!("Temperature limit must be {MIN_TEMP}-{TJ_MAX} C"));
        }
        Ok(())
    }

    /// Change one field (0 PL1, 1 PL2, 2 tau, 3 temperature), staying in range.
    pub fn adjust(&mut self, field: usize, up: bool, step: u32) {
        let nudge = |v: u32, lo: u32, hi: u32| if up { v + step } else { v.saturating_sub(step) }.clamp(lo, hi);
        match field {
            0 => self.pl1 = nudge(self.pl1, MIN_WATTS, MAX_PL1),
            1 => self.pl2 = nudge(self.pl2, MIN_WATTS, MAX_PL2),
            2 => {
                let i = TAUS.iter().position(|t| *t >= self.tau).unwrap_or(TAUS.len() - 1);
                self.tau = TAUS[if up { (i + 1).min(TAUS.len() - 1) } else { i.saturating_sub(1) }];
            }
            _ => self.temp = nudge(self.temp, MIN_TEMP, TJ_MAX),
        }
        self.follow(field);
    }

    /// After changing PL1 (0) or PL2 (1), move the other so PL1 never exceeds PL2.
    pub fn follow(&mut self, field: usize) {
        match field {
            0 => self.pl2 = self.pl2.max(self.pl1),
            1 => self.pl1 = self.pl1.min(self.pl2),
            _ => {}
        }
    }
}

/// Units from MSR 0x606.
#[derive(Clone, Copy, Debug)]
pub struct Units {
    pub watt: f64,
    pub joule: f64,
    pub second: f64,
}

impl Units {
    pub fn decode(raw: u64) -> Self {
        let inv = |shift: u32, mask: u64| 1.0 / (1u64 << (raw >> shift & mask)) as f64;
        Units { watt: inv(0, 15), joule: inv(8, 31), second: inv(16, 15) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PowerLimits {
    pub pl1: f64,
    pub pl2: f64,
    pub tau: f64,
}

fn tau_seconds(bits: u64, u: Units) -> f64 {
    (1u64 << (bits & 31)) as f64 * (1.0 + (bits >> 5 & 3) as f64 / 4.0) * u.second
}

pub fn decode_power(raw: u64, u: Units) -> PowerLimits {
    PowerLimits {
        pl1: (raw & 0x7FFF) as f64 * u.watt,
        pl2: (raw >> 32 & 0x7FFF) as f64 * u.watt,
        tau: tau_seconds(raw >> 17 & 0x7F, u),
    }
}

/// Put new limits into an existing 0x610 value, keeping the bits we don't manage.
pub fn encode_power(raw: u64, l: &Limits, u: Units) -> u64 {
    let watts = |w: u32| ((w as f64 / u.watt) as u64) & 0x7FFF;
    let miss = |bits: &u64| (tau_seconds(*bits, u) - l.tau as f64).abs();
    let tau = (0..128u64).min_by(|a, b| miss(a).total_cmp(&miss(b))).unwrap();
    raw & !PL_FIELDS | watts(l.pl1) | 1 << 15 | tau << 17 | watts(l.pl2) << 32 | 1 << 47
}

pub fn decode_temp(raw: u64) -> u32 {
    (raw >> 16 & 0xFF) as u32 - (raw >> 24 & 0x3F) as u32
}

pub fn encode_temp(raw: u64, temp: u32) -> u64 {
    let tj = (raw >> 16 & 0xFF) as u32;
    raw & !(0x3F << 24) | (tj.saturating_sub(temp).min(0x3F) as u64) << 24
}

/// Active causes from MSR 0x64F; the upper half is only a sticky log.
pub fn throttle_reasons(raw: u64) -> Vec<&'static str> {
    const BITS: [(u32, &str); 11] = [
        (0, "PROCHOT"), (1, "Thermal"), (4, "Residency"), (5, "Avg thermal"), (6, "VR thermal"),
        (7, "VR current"), (8, "Other"), (10, "PL1"), (11, "PL2"), (12, "Max turbo"), (13, "Turbo transition"),
    ];
    BITS.iter().filter(|(b, _)| raw >> b & 1 == 1).map(|(_, n)| *n).collect()
}

/// The value to restore later: a register still holding what we wrote keeps the
/// saved original, anything else was set by firmware or Windows and is the new original.
pub fn original<T: PartialEq + Copy>(current: T, applied: Option<T>, saved: Option<T>) -> T {
    match saved {
        Some(s) if applied == Some(current) => s,
        _ => current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Values read from this laptop.
    const UNIT: u64 = 0x000a_0e03;
    const PL: u64 = 0x0042_8550_00df_8410;
    const MMIO: u64 = 0x0042_81e0_00df_8168;
    const TEMP: u64 = 0x0a64_0000;

    #[test]
    fn decodes_this_laptop() {
        let u = Units::decode(UNIT);
        assert_eq!(decode_power(PL, u), PowerLimits { pl1: 130.0, pl2: 170.0, tau: 56.0 });
        assert_eq!(decode_power(MMIO, u), PowerLimits { pl1: 45.0, pl2: 60.0, tau: 56.0 });
        assert_eq!(decode_temp(TEMP), 90);
    }

    #[test]
    fn encoding_round_trips_and_keeps_other_bits() {
        let u = Units::decode(UNIT);
        assert_eq!(encode_power(PL, &Limits { pl1: 130, pl2: 170, tau: 56, temp: 90 }, u), PL);
        for tau in TAUS {
            let raw = encode_power(PL, &Limits { pl1: 55, pl2: 120, tau, temp: 90 }, u);
            assert_eq!(decode_power(raw, u), PowerLimits { pl1: 55.0, pl2: 120.0, tau: tau as f64 });
            assert_eq!(raw & !PL_FIELDS, PL & !PL_FIELDS);
        }
        for t in MIN_TEMP..=TJ_MAX {
            let raw = encode_temp(TEMP, t);
            assert_eq!(decode_temp(raw), t);
            assert_eq!(raw & 0xC0FF_FFFF, TEMP & 0xC0FF_FFFF);
        }
    }

    #[test]
    fn rejects_out_of_range() {
        let ok = Limits { pl1: 55, pl2: 120, tau: 28, temp: 90 };
        assert!(ok.check().is_ok());
        for bad in [
            Limits { pl1: 5, ..ok }, Limits { pl1: 158, pl2: 170, ..ok }, Limits { pl2: 54, ..ok },
            Limits { pl2: 171, ..ok }, Limits { tau: 3, ..ok }, Limits { temp: 59, ..ok }, Limits { temp: 101, ..ok },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn adjusting_never_leaves_the_valid_range() {
        for field in 0..4 {
            for up in [true, false] {
                let mut l = Limits { pl1: 55, pl2: 120, tau: 28, temp: 90 };
                for _ in 0..200 {
                    l.adjust(field, up, 5);
                    l.check().unwrap();
                }
            }
        }
    }

    #[test]
    fn reasons_ignore_the_log_half() {
        assert_eq!(throttle_reasons(0x9d03_0002), ["Thermal"]);
        assert!(throttle_reasons(0x9d03_0000).is_empty());
    }

    #[test]
    fn original_survives_restarting_the_app() {
        assert_eq!(original(1, None, None), 1);
        assert_eq!(original(2, Some(2), Some(1)), 1);
        assert_eq!(original(3, Some(2), Some(1)), 3);
    }
}
