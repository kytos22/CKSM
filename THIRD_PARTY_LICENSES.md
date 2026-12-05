# Licenses and attributions

English | [Español](docs/es/THIRD_PARTY_LICENSES.md)

SPM source code is distributed under **AGPL-3.0-only**. The portable package includes build dependency notices under `licenses/`. `Cargo.lock` pins dependencies. `scripts/Package.ps1` generates the license index and copies notices shipped with the crates, including the fonts bundled by egui. [License](LICENSE)

| Source | License and use |
| --- | --- |
| HallJoy, commit `df985ae7f7c242d5846643b4eae65a4c5544ae2d` | AGPL-3.0. Position tables, calibration curves and read behavior were ported to Rust with attribution in `mapper.rs`. [License](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/LICENSE) · [Protocol source](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/src/HallJoyProject/HallJoy/corsair_k70_tkl_protocol.h) |
| OpenLinkHub, commit `84cdcb03ffe81850bd5239014bfd126538901ea8` | GPL-3.0. Consulted for protocol facts, polling rate codes and bit positions in the Spanish ISO digital map. [License](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/LICENSE) |
| OpenMouse Project mouse-protocol | AGPL-3.0. Its Logitech capture notes and format 7 profile layout were used to implement independent Rust readers. [License](https://github.com/OpenMouse-Project/mouse-protocol/blob/main/LICENSE) · [Onboard profile notes](https://github.com/OpenMouse-Project/mouse-protocol/blob/main/docs/logitech-onboard-profiles.md) |
| PeriHub, commit `d0f51b13e5bb5a7c004ce6508284c48a660f5ca9` | MIT. Consulted for Bragi constants and semantics. [License](https://github.com/hex-dump/perihub/blob/d0f51b13e5bb5a7c004ce6508284c48a660f5ca9/LICENSE) |
| ckb-next and OpenRGB | GPL-2.0 and GPL-2.0-or-later, respectively. Consulted for device identification and protocol references. [ckb-next](https://github.com/ckb-next/ckb-next) · [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) |
| Corsair | Consulted the public manual and public implementation of the layout getter. The distribution excludes Corsair firmware, software and graphics. |

SPM is an independent project. The product name identifies compatibility.

`notices/` contains upstream license files for crates.io packages that omit them. [egui and eframe](https://github.com/emilk/egui/blob/3c6eb8261c3293ad9c7ea1ed58487e038860ebef/LICENSE-MIT) · [AccessKit](https://github.com/AccessKit/accesskit/blob/f3026222559c7f5f46d8f25cb7404de68eb149f0/LICENSE-MIT) · [gl-rs](https://github.com/rust-windowing/gl-rs/blob/ea503e8d5fb6d73c6030e6191ce738cd3bf3433e/LICENSE) · [profiling](https://github.com/aclysma/profiling/blob/8271551172eb6fa4cba47369aedd93790c623df9/LICENSE-MIT)
