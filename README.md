# OxideCPU

Power limits, a thermal limit and CPU monitoring for the Intel Core i9-14900HX on Windows. It comes
in two versions that share the same code and settings:

- `oxidecpu-gui.exe`: a desktop window.
- `oxidecpu.exe`: a terminal app. Its keys are listed at the bottom of the screen.

![Desktop app: dials for temperature, power and clock, history graphs, all 24 cores, and the limit controls](docs/desktop.png)

![Terminal app: the same readings and limits as text](docs/terminal.png)

*Both screenshots show demo mode, with made-up readings.*

Both ask for administrator rights, and offer to install the bundled PawnIO driver if it is missing.
Only one can be open at a time. Nothing changes until you apply it, and limits reset when you restart
unless you turn on *Apply at startup*.

## Compatibility

OxideCPU has been tested on one laptop, and refuses to start on any CPU other than the i9-14900HX.

| | Status |
| --- | --- |
| Lenovo ThinkBook 16p G5 IRX, i9-14900HX | Tested |
| Other laptops with the i9-14900HX | Should start, but untested. The firmware may lock the limits; OxideCPU then says so |
| Any other Intel CPU, any AMD or ARM CPU | Not supported |
| Windows 11 (64-bit) | Tested on Pro, build 26300 |
| Windows 10 | Untested |
| Secure Boot and Memory Integrity | Tested with both on. Neither has to be turned off, except Memory Integrity for undervolting |
| PawnIO driver | Tested with 2.2.0, which is bundled |

What works on the tested laptop:

| | Status |
| --- | --- |
| Clock, load and temperature per core; package power; voltage; limit reasons | Works |
| Lowering the power limits (PL1, PL2, Tau) | Works |
| Raising power above what Intel/Lenovo software allows | Not possible: a second limit applies, and the lower one wins |
| Temperature limit | Can be set, but other software overwrites it within seconds unless *Keep limits applied* is on |
| Apply at startup | Not yet tested across a restart |
| Undervolting | Not working so far: a -10 mV test was refused with Memory Integrity on, and it has not been tried with it off. Experimental and off by default. Needs Memory Integrity and other Windows virtualization features off, and a BIOS that allows it |
| BD PROCHOT, Speed Shift | Not supported |

- **Other tuning tools:** ThrottleStop, Intel XTU and similar tools set the same limits. Don't use
  them at the same time.
- **Games:** some anti-cheat systems are reported to object to the PawnIO driver.

### Undervolting

A lower voltage means less heat at the same speed, but too low a voltage freezes or crashes Windows.
Save your work first, go down in small steps, and test each one under load. An undervolt is never
applied by itself, not even at startup, so restarting always clears it.

Memory Integrity protects Windows from malicious drivers. OxideCPU does not turn it off for you, and
keeping it on is the safer choice.

[docs/design.md](docs/design.md) explains how the limits behave and why.

## Building

    cargo build --workspace --release

The programs end up in `target\release`. With Rust's `x86_64-pc-windows-gnu` toolchain, a one-time
setup is needed, because its own `dlltool` does not work without a separate assembler:

    rustup component add llvm-tools

Then copy `llvm-ar.exe` from the toolchain's `lib\rustlib\x86_64-pc-windows-gnu\bin` folder to
`%USERPROFILE%\.cargo\bin\dlltool.exe`.

## Command line

- `--demo` (both apps) shows the interface with made-up readings. It never touches the CPU and needs
  no administrator rights.
- `--apply` (both apps) applies the saved startup limits once. Used by the startup task.
- `oxidecpu --status FILE` writes one reading to a file and changes nothing.

`--apply` and `--status` need an administrator terminal.

## License

OxideCPU is licensed under the [Apache License 2.0](LICENSE). The files below keep their own licenses.

## Bundled third-party files

- `gui/assets/B612-*.ttf`: the B612 typeface, SIL Open Font License (`gui/assets/B612-OFL.txt`).
- `assets/PawnIO_setup.exe`: PawnIO 2.2.0, © namazso, proprietary freeware, redistributed unmodified.
  <https://pawnio.eu/>
- `assets/IntelMSR.bin`, `assets/IntelMCHBAR.bin`: PawnIO.Modules 0.2.12, LGPL-2.1-or-later
  (`assets/PawnIO.Modules-COPYING.txt`).
  Source: <https://github.com/namazso/PawnIO.Modules/tree/0.2.12>
