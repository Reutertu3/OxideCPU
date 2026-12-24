# OxideCPU design

A simplified ThrottleStop for one machine: ThinkBook 16p G5 IRX, i9-14900HX.
It sets power and thermal limits and shows detailed CPU readings.

## Decisions

- **Driver:** the official signed PawnIO, with its installer and signed modules embedded in our exe.
  Our own driver build would need Microsoft signing; WinRing0 is blocked by Windows.
- **No undervolting.** The CPU refused a -10 mV test write (overclocking mailbox, MSR 0x150, completion
  code 1) with Memory Integrity on. Finding out whether Windows or the BIOS blocks it means turning off
  several Windows protections, which is not worth it, so the feature was removed.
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
B612 type, warm glass panels, round instruments. Its green-ended progress ramp is reversed here,
because the far end is a limit rather than "arrived".

- **The graph is the control.** Limits are lines on the power and temperature graphs, so a limit is set
  against what the CPU has been doing. The numbers beside them do the same from the keyboard.
- **The limit in force is drawn over time,** because Intel/Lenovo's limit moves and usually decides.
- **The power scale is a square root,** as on many meters: the laptop mostly runs at 10-60 W, which a
  straight 0-180 W scale would squeeze into the bottom third.
- **Details are optional** and replace the core bars, so everything fits the smallest window without scrolling.

## Known gaps

- "Apply at startup" writes once, so the temperature limit is soon overwritten unless the app is open.
- PawnIO's module does not allow BD PROCHOT (0x1FC) or Speed Shift (0x774).
