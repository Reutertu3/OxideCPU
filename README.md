# OxideCPU

Power limits, a thermal limit and CPU monitoring for the Intel Core i9-14900HX on Windows. It comes
in two versions that share the same code and settings:

- `oxidecpu-gui.exe`: a desktop window.
- `oxidecpu.exe`: a terminal app. Its keys are listed at the bottom of the screen.

![Desktop app: power and temperature graphs with limit lines to drag, and a bar for each of the 24 cores](docs/desktop.png)

*Show details* adds every core's numbers, and the lowest, mean and highest readings since opening:

![Desktop app with details: a table of all cores and a table of readings](docs/desktop-details.png)

![Terminal app: the same readings and limits as text](docs/terminal.png)

*All screenshots show demo mode, with made-up readings.*

Both ask for administrator rights, and offer to install the bundled PawnIO driver if it is missing.
Only one can be open at a time. Nothing changes until you apply it, and limits reset when you restart
unless you turn on *Apply at startup*.

In the desktop app, drag a limit line or edit its number, then apply. A dashed line differs from what the
CPU is set to now. The darker area shows what was above the limit in force, which Intel/Lenovo software can
keep lower than yours.

## Compatibility

OxideCPU has been tested on one laptop, and refuses to start on any CPU other than the i9-14900HX.

| | Status |
| --- | --- |
| Lenovo ThinkBook 16p G5 IRX, i9-14900HX | Tested |
| Other laptops with the i9-14900HX | Should start, but untested. The firmware may lock the limits; OxideCPU then says so |
| Any other Intel CPU, any AMD or ARM CPU | Not supported |
| Windows 11 (64-bit) | Tested on Pro, build 26300 |
| Windows 10 | Untested |
| Secure Boot and Memory Integrity | Tested with both on. Neither has to be turned off |
| PawnIO driver | Tested with 2.2.0, which is bundled |

What works on the tested laptop:

| | Status |
| --- | --- |
| Clock, load and temperature per core; package power; voltage; limit reasons | Works |
| Lowering the power limits (PL1, PL2, Tau) | Works |
| Raising power above what Intel/Lenovo software allows | Not possible: a second limit applies, and the lower one wins |
| Temperature limit | Can be set, but other software overwrites it within seconds unless *Keep limits applied* is on |
| Apply at startup | Not yet tested across a restart |
| Ring clock and graphics power | Shown if readable; not yet checked on the laptop |
| Undervolting, BD PROCHOT, Speed Shift | Not supported |

- **Other tuning tools:** ThrottleStop, Intel XTU and similar tools set the same limits. Don't use
  them at the same time.
- **Games:** some anti-cheat systems are reported to object to the PawnIO driver.

[docs/design.md](docs/design.md) explains how the limits behave and why.

## Building

GitHub builds and tests every push to `main` and every pull request. Signed-in users can download the
programs from a finished run on the [Actions page](https://github.com/Reutertu3/OxideCPU/actions),
under *Artifacts*.

To publish a release, set the same `version` in `Cargo.toml` and `gui/Cargo.toml`, build once so
`Cargo.lock` follows, commit and push, then push a matching tag. GitHub builds it and adds the
programs to the [Releases page](https://github.com/Reutertu3/OxideCPU/releases):

    git tag v0.1.0
    git push origin v0.1.0

To build the programs yourself:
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
