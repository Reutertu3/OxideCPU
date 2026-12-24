# OxideCPU

Power limits, a thermal limit and CPU monitoring for the i9-14900HX, in a Windows terminal.

    cargo build --release
    target\release\oxidecpu.exe

It asks for administrator rights, and offers to install the bundled PawnIO driver if it is missing.
Keys are listed at the bottom of the screen. See [docs/design.md](docs/design.md) for how limits
behave on this laptop.

Command line (from an administrator terminal):

- `oxidecpu --status FILE` writes one reading to a file. Changes nothing.
- `oxidecpu --apply` applies the saved startup limits once. Used by the startup task.

## Bundled third-party files

- `assets/PawnIO_setup.exe`: PawnIO 2.2.0, © namazso, proprietary freeware, redistributed unmodified.
  <https://pawnio.eu/>
- `assets/IntelMSR.bin`, `assets/IntelMCHBAR.bin`: PawnIO.Modules 0.2.12, LGPL-2.1-or-later
  (`assets/PawnIO.Modules-COPYING.txt`).
  Source: <https://github.com/namazso/PawnIO.Modules/tree/0.2.12>
