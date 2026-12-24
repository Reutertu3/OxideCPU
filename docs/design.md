# OxideCPU design

A simplified ThrottleStop for one machine: ThinkBook 16p G5 IRX, i9-14900HX.
It sets power and thermal limits and shows detailed CPU readings.

## Decisions

- **Driver:** the official signed PawnIO, with its installer and signed modules embedded in our exe.
  Our own driver build would need Microsoft signing; WinRing0 is blocked by Windows.
- **Undervolting is opt-in** and separate from profiles, startup and "keep applied". See below.
- **Limits reset on reboot** unless the user turns on "apply at startup".
- **Nothing is written until Enter.** Values are range-checked, written, and read back. The previous
  register values are saved first so Restore works even after restarting the app.
- **Files live in `C:\Program Files\OxideCPU`,** because an elevated program must not trust files
  that non-admin programs can edit.

## What the hardware check found (read-only, 60 s)

- No limit is locked by firmware.
- Two package power limits exist and the lower one wins. MSR 0x610 stayed at 130/170 W. The MMIO copy
  (MCHBAR 0x59A0) moved between 32 and 100 W for PL1, most likely driven by Intel Dynamic Tuning.
  PawnIO's module can read that copy but not write it, so **OxideCPU can lower power but cannot raise
  it above the platform's limit**.
- The temperature limit (MSR 0x1A2) switches between 90 and 94 °C every few seconds. A custom value
  needs "keep applied", which only works while the app is open.

## Two apps

The root package is a library (CPU access, limits, settings, `session.rs`) plus the terminal app;
`gui/` is the desktop app. A system-wide lock stops both from running at once, since they would fight
over the limits.

The desktop app uses egui: native Rust with GPU drawing and no WebView. GPUI was ruled out because it
needs Microsoft's shader compiler and SDK on Windows. The look comes from OxideSend's `style.css`:
B612 type, warm glass panels, round instruments. Its green-ended progress ramp is reversed on the
dials, where the far end is a limit rather than "arrived".

## Undervolting

Offsets go through the overclocking mailbox (MSR 0x150), 0 to -150 mV, never positive. Intel does not
document it; the format comes from intel-undervolt and linux-intel-undervolt, written for older chips.
**No undervolt has succeeded on real hardware yet.** With Memory Integrity on, the test laptop answered
reads (0 mV on both planes) but refused a -10 mV write with completion code 1. Whether the BIOS or the
hypervisor refused it is unknown. So the code is defensive:

- Under a hypervisor (Memory Integrity, Hyper-V, WSL) the app sends no voltage command at all. Only the
  ignored test `live_undervolt` does.
- Cores (plane 0) and cache (plane 2) get the same offset, since they share a supply. That this holds
  for Raptor Lake is an assumption.
- Every write is read back. If either plane fails, both go back to what they were.
- It is never applied automatically, so a crash is always cleared by restarting.

## Known gaps

- "Apply at startup" writes once, so the temperature limit is soon overwritten unless the app is open.
- PawnIO's module does not allow BD PROCHOT (0x1FC) or Speed Shift (0x774).
