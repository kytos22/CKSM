# Licencias y atribuciones

[English](../../THIRD_PARTY_LICENSES.md) | Español

El código de este proyecto se distribuye bajo **AGPL-3.0-only**. Consulta [LICENSE](../../LICENSE). El paquete adjunta los avisos de las dependencias compiladas en `licenses/`. `Cargo.lock` fija las versiones y `scripts/Package.ps1` genera la lista de licencias y copia los avisos que traen los crates, incluidas las fuentes que incorpora egui.

| Origen | Licencia y uso |
| --- | --- |
| HallJoy, commit `df985ae7f7c242d5846643b4eae65a4c5544ae2d` | AGPL-3.0. Tablas de posiciones, curvas de calibración y comportamiento de lectura portados a Rust con atribución en `mapper.rs`. [Licencia](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/LICENSE) · [Código de protocolo](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/src/HallJoyProject/HallJoy/corsair_k70_tkl_protocol.h) |
| OpenLinkHub, commit `84cdcb03ffe81850bd5239014bfd126538901ea8` | GPL-3.0. Fuente consultada para hechos del protocolo, códigos de polling y posiciones de bits del mapa digital ISO español. [Licencia](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/LICENSE) |
| OpenMouse Project mouse-protocol | AGPL-3.0. Se consultaron las capturas Logitech y el formato de perfil 7 para implementar lectores propios en Rust. [Licencia](https://github.com/OpenMouse-Project/mouse-protocol/blob/main/LICENSE) · [Notas sobre perfiles integrados](https://github.com/OpenMouse-Project/mouse-protocol/blob/main/docs/logitech-onboard-profiles.md) |
| PeriHub, commit `d0f51b13e5bb5a7c004ce6508284c48a660f5ca9` | MIT. Se consultaron constantes y semántica Bragi. [Licencia](https://github.com/hex-dump/perihub/blob/d0f51b13e5bb5a7c004ce6508284c48a660f5ca9/LICENSE) |
| ckb-next y OpenRGB | GPL-2.0 y GPL-2.0-or-later, respectivamente. Se consultaron informes de identificación y referencias de protocolo. [ckb-next](https://github.com/ckb-next/ckb-next) · [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) |
| Corsair | Se consultaron el manual público y la implementación pública del getter de región. Firmware, software y recursos gráficos del fabricante quedan fuera de la distribución. |

El nombre del producto se utiliza para indicar compatibilidad. Este proyecto es independiente de Corsair.

Los paquetes de crates.io que omiten el archivo de licencia se complementan en `notices/` con los textos de sus repositorios. Esta carpeta cubre [egui y eframe](https://github.com/emilk/egui/blob/3c6eb8261c3293ad9c7ea1ed58487e038860ebef/LICENSE-MIT), [AccessKit](https://github.com/AccessKit/accesskit/blob/f3026222559c7f5f46d8f25cb7404de68eb149f0/LICENSE-MIT), [gl-rs](https://github.com/rust-windowing/gl-rs/blob/ea503e8d5fb6d73c6030e6191ce738cd3bf3433e/LICENSE) y [profiling](https://github.com/aclysma/profiling/blob/8271551172eb6fa4cba47369aedd93790c623df9/LICENSE-MIT).
