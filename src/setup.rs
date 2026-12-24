//! Elevation, driver install and the opt-in startup task.
use crate::{config, pawnio};
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::process::Command;

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(hwnd: *mut c_void, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> isize;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(security: *const c_void, owned: i32, name: *const u16) -> *mut c_void;
}

/// Refuse to run next to another copy: two of them would fight over the limits.
/// The lock is released when the process ends.
pub fn claim_single_instance() -> Result<(), String> {
    const ERROR_ALREADY_EXISTS: i32 = 183;
    let name: Vec<u16> = "Global\\OxideCPU\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    let error = std::io::Error::last_os_error();
    if handle.is_null() || error.raw_os_error() == Some(ERROR_ALREADY_EXISTS) {
        return Err("OxideCPU is already open, in its window or in a terminal.".into());
    }
    Ok(())
}

static INSTALLER: &[u8] = include_bytes!("../assets/PawnIO_setup.exe");
const TASK: &str = "OxideCPU";

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Start this program again through the Windows admin prompt.
pub fn relaunch_as_admin() -> Result<(), String> {
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let r = unsafe {
        ShellExecuteW(std::ptr::null_mut(), wide(OsStr::new("runas")).as_ptr(), wide(exe.as_os_str()).as_ptr(), std::ptr::null(), std::ptr::null(), 1)
    };
    if r > 32 { Ok(()) } else { Err("OxideCPU needs administrator rights to reach the CPU".into()) }
}

/// Run the bundled PawnIO installer. Ask the user first.
pub fn install_driver() -> Result<(), String> {    // Unpacked to an admin-only folder so nothing can swap it before it runs.
    let path = config::dir().join("PawnIO_setup.exe");
    std::fs::create_dir_all(config::dir()).and_then(|_| std::fs::write(&path, INSTALLER)).map_err(|e| e.to_string())?;
    let status = Command::new(&path).status();
    let _ = std::fs::remove_file(&path);
    status.map_err(|e| format!("cannot start the PawnIO installer: {e}"))?;
    if pawnio::driver_available() {
        Ok(())
    } else {
        Err("PawnIO is still not available; finish its installer, restart Windows if asked, then try again".into())
    }
}

fn schtasks(args: &[&str]) -> Result<(), String> {
    let out = Command::new("schtasks").args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// Run `oxidecpu --apply` once at boot, from an admin-only copy of this program.
pub fn enable_boot_task() -> Result<(), String> {
    let exe = config::dir().join("oxidecpu.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me != exe {
        std::fs::create_dir_all(config::dir()).and_then(|_| std::fs::copy(&me, &exe)).map_err(|e| format!("cannot copy to {}: {e}", exe.display()))?;
    }
    let xml = config::dir().join("task.xml");
    let bytes: Vec<u8> = std::iter::once(0xFEFF).chain(task_xml(&exe.to_string_lossy()).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&xml, bytes).map_err(|e| e.to_string())?;
    let r = schtasks(&["/create", "/tn", TASK, "/xml", &xml.to_string_lossy(), "/f"]);
    let _ = std::fs::remove_file(&xml);
    r
}

pub fn disable_boot_task() -> Result<(), String> {
    schtasks(&["/delete", "/tn", TASK, "/f"])
}

fn task_xml(exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><BootTrigger><Enabled>true</Enabled></BootTrigger></Triggers>
  <Principals><Principal id="A"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT5M</ExecutionTimeLimit>
  </Settings>
  <Actions Context="A"><Exec><Command>{exe}</Command><Arguments>--apply</Arguments></Exec></Actions>
</Task>"#
    )
}
