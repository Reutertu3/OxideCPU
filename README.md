# OxideCPU

Power limits, a thermal limit and CPU monitoring for the i9-14900HX on Windows, in two versions that
share the same code and settings:

- `oxidecpu-gui.exe`: a desktop window.
- `oxidecpu.exe`: a terminal app. Its keys are listed at the bottom of the screen.

Both ask for administrator rights, and offer to install the bundled PawnIO driver if it is missing.
Only one can be open at a time. See [docs/design.md](docs/design.md) for how limits behave on this
laptop.

## Building

    cargo build --workspace --release

The programs end up in `target\release`. With Rust's `x86_64-pc-windows-gnu` toolchain, a one-time
setup is needed, because its own `dlltool` does not work without a separate assembler:

    rustup component add llvm-tools

Then copy `llvm-ar.exe` from the toolchain's `lib\rustlib\x86_64-pc-windows-gnu\bin` folder to
`%USERPROFILE%\.cargo\bin\dlltool.exe`.

`oxidecpu-gui --demo` opens the window with made-up readings and never touches the CPU.

Terminal app options (from an administrator terminal):

- `oxidecpu --status FILE` writes one reading to a file. Changes nothing.
- `oxidecpu --apply` applies the saved startup limits once. Used by the startup task.

## Bundled third-party files

- `gui/assets/B612-*.ttf`: the B612 typeface, SIL Open Font License (`gui/assets/B612-OFL.txt`).
- `assets/PawnIO_setup.exe`: PawnIO 2.2.0, © namazso, proprietary freeware, redistributed unmodified.
  <https://pawnio.eu/>
- `assets/IntelMSR.bin`, `assets/IntelMCHBAR.bin`: PawnIO.Modules 0.2.12, LGPL-2.1-or-later
  (`assets/PawnIO.Modules-COPYING.txt`).
  Source: <https://github.com/namazso/PawnIO.Modules/tree/0.2.12>
