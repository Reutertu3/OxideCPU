//! Minimal client for the PawnIO driver (replaces PawnIOLib.dll).
use std::ffi::c_void;
use std::ptr::{null, null_mut};

type Handle = *mut c_void;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *const c_void, disp: u32, flags: u32, tmpl: Handle) -> Handle;
    fn DeviceIoControl(h: Handle, code: u32, inp: *const c_void, in_len: u32, out: *mut c_void, out_len: u32, ret: *mut u32, ov: *mut c_void) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

const LOAD: u32 = (41394 << 16) | (0x821 << 2);
const EXECUTE: u32 = (41394 << 16) | (0x841 << 2);
const NAME_LEN: usize = 32;

pub static MSR_MODULE: &[u8] = include_bytes!("../assets/IntelMSR.bin");
pub static MCHBAR_MODULE: &[u8] = include_bytes!("../assets/IntelMCHBAR.bin");

/// A driver handle with one signed module loaded into it.
pub struct Module(Handle);

// The handle is only a kernel object reference; it is not tied to a thread.
unsafe impl Send for Module {}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn last_error(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

fn open_device() -> Result<Module, String> {
    let path: Vec<u16> = "\\\\?\\GLOBALROOT\\Device\\PawnIO\0".encode_utf16().collect();
    // GENERIC_READ | GENERIC_WRITE, share all, OPEN_EXISTING
    let h = unsafe { CreateFileW(path.as_ptr(), 0xC000_0000, 7, null(), 3, 0, null_mut()) };
    if h as isize == -1 {
        return Err(last_error("cannot open the PawnIO driver"));
    }
    Ok(Module(h))
}

pub fn driver_available() -> bool {
    open_device().is_ok()
}

impl Module {
    pub fn load(blob: &[u8]) -> Result<Self, String> {
        let m = open_device()?;
        let mut ret = 0;
        let ok = unsafe { DeviceIoControl(m.0, LOAD, blob.as_ptr().cast(), blob.len() as u32, null_mut(), 0, &mut ret, null_mut()) };
        if ok == 0 {
            return Err(last_error("PawnIO rejected the module"));
        }
        Ok(m)
    }

    fn call(&self, func: &str, input: &[u64], out: &mut [u64]) -> Result<(), String> {
        assert!(func.len() < NAME_LEN);
        let mut buf = [0u64; 8];
        let cells = NAME_LEN / 8;
        buf[cells..cells + input.len()].copy_from_slice(input);
        for (i, b) in func.bytes().enumerate() {
            buf[i / 8] |= (b as u64) << (8 * (i % 8));
        }
        let in_len = (NAME_LEN + size_of_val(input)) as u32;
        let out_len = size_of_val(out) as u32;
        let mut ret = 0;
        let ok = unsafe {
            DeviceIoControl(self.0, EXECUTE, buf.as_ptr().cast(), in_len, out.as_mut_ptr().cast(), out_len, &mut ret, null_mut())
        };
        if ok == 0 {
            return Err(last_error(func));
        }
        if ret != out_len {
            return Err(format!("{func}: driver returned {ret} of {out_len} bytes"));
        }
        Ok(())
    }

    fn read(&self, func: &str, arg: u64) -> Result<u64, String> {
        let mut out = [0];
        self.call(func, &[arg], &mut out).map_err(|e| format!("{e} (at {arg:#x})"))?;
        Ok(out[0])
    }

    pub fn read_msr(&self, msr: u64) -> Result<u64, String> {
        self.read("ioctl_read_msr", msr)
    }

    pub fn write_msr(&self, msr: u64, value: u64) -> Result<(), String> {
        self.call("ioctl_write_msr", &[msr, value], &mut []).map_err(|e| format!("{e} (at {msr:#x})"))
    }

    pub fn read_mmio(&self, offset: u64) -> Result<u64, String> {
        self.read("ioctl_read_qword", offset)
    }
}
