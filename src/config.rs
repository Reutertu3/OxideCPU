//! Settings and restore data. Kept in Program Files because the app runs elevated
//! and non-admin programs must not be able to edit what it applies.
use crate::limits::Limits;
use crate::voltage::{self, Words};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::PathBuf;

pub fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into())).join("OxideCPU")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub selected: usize,
    pub keep_applied: bool,
    /// The user turned undervolting on. Older settings files don't have this.
    #[serde(default)]
    pub undervolt_allowed: bool,
    /// Last undervolt that worked, in mV. Offered again, never applied by itself.
    #[serde(default)]
    pub undervolt: u32,
    /// Limits applied at startup; None means limits reset on reboot.
    pub at_boot: Option<Limits>,
    pub profiles: Vec<Profile>,
}

impl Default for Config {
    fn default() -> Self {
        let p = |name: &str, pl1, pl2, tau, temp| Profile { name: name.into(), limits: Limits { pl1, pl2, tau, temp } };
        Config {
            selected: 1,
            keep_applied: false,
            undervolt_allowed: false,
            undervolt: 0,
            at_boot: None,
            profiles: vec![p("Quiet", 30, 45, 28, 80), p("Balanced", 55, 120, 28, 90), p("Performance", 130, 170, 56, 95)],
        }
    }
}

impl Config {
    pub fn check(&self) -> Result<(), String> {
        if self.selected >= self.profiles.len() {
            return Err("selected profile does not exist".into());
        }
        voltage::check(self.undervolt)?;
        self.profiles.iter().map(|p| &p.limits).chain(&self.at_boot).try_for_each(Limits::check)
    }
}

/// What we last wrote and what was there before, as raw register values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub power_original: Option<u64>,
    pub power_applied: Option<u64>,
    pub temp_original: Option<u64>,
    pub temp_applied: Option<u64>,
    pub voltage_original: Option<Words>,
    pub voltage_applied: Option<Words>,
}

fn load<T: DeserializeOwned + Default>(file: &str) -> Result<T, String> {
    let path = dir().join(file);
    match std::fs::read_to_string(&path) {
        Ok(s) => toml::from_str(&s).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn save<T: Serialize>(file: &str, value: &T) -> Result<(), String> {
    let path = dir().join(file);
    let tmp = path.with_extension("tmp");
    let text = toml::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir())
        .and_then(|_| std::fs::write(&tmp, text))
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("cannot save {}: {e}", path.display()))
}

pub fn load_config() -> Result<Config, String> {
    let c: Config = load("config.toml")?;
    c.check().map_err(|e| format!("config.toml: {e}"))?;
    Ok(c)
}
pub fn save_config(c: &Config) -> Result<(), String> {
    save("config.toml", c)
}
pub fn load_state() -> Result<State, String> {
    load("restore.toml")
}
pub fn save_state(s: &State) -> Result<(), String> {
    save("restore.toml", s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_round_trip() {
        let mut c = Config::default();
        c.check().unwrap();
        c.at_boot = Some(c.profiles[0].limits);
        assert_eq!(toml::from_str::<Config>(&toml::to_string_pretty(&c).unwrap()).unwrap(), c);
        let s = State { power_original: Some(0x0042_8550_00df_8410), ..State::default() };
        assert_eq!(toml::from_str::<State>(&toml::to_string_pretty(&s).unwrap()).unwrap(), s);
    }

    #[test]
    fn reads_files_from_before_undervolting() {
        let new = toml::to_string_pretty(&Config::default()).unwrap();
        let old: String = new.lines().filter(|l| !l.starts_with("undervolt")).map(|l| format!("{l}\n")).collect();
        assert_ne!(new.trim(), old.trim());
        assert_eq!(toml::from_str::<Config>(&old).unwrap(), Config::default());
    }

    #[test]
    fn rejects_unsafe_edits() {
        assert!(Config { undervolt: 500, ..Config::default() }.check().is_err());
        let at_boot = Some(Limits { pl1: 1, pl2: 1, tau: 1, temp: 10 });
        assert!(Config { at_boot, ..Config::default() }.check().is_err());
    }
}
