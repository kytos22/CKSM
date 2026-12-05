# SPM — Standalone Peripheral Manager

[English](../../README.md) | Español

SPM es una aplicación portable escrita en Rust para Windows 11 x64. Registra tus periféricos una vez, cambia de dispositivo desde el selector y revisa los cambios antes de aplicarlos. Los dispositivos registrados siguen visibles cuando se desconectan. El plugin de Stream Deck muestra la batería y otras lecturas mientras SPM está abierto.

| Dispositivo | Qué puedes hacer en SPM |
| --- | --- |
| Corsair K70 PRO TKL Hall Effect | Ver el recorrido de las teclas, editar la actuación y Rapid Trigger, configurar la iluminación RGB, los perfiles y la frecuencia de sondeo. |
| Logitech G PRO X SUPERLIGHT 2 | Consultar la batería y la conexión, ajustar los DPI y la frecuencia de sondeo, editar botones y perfiles de memoria interna. |
| ASTRO A50 (5.ª generación) | Consultar la batería y la mezcla de juego y voz, ajustar el volumen, el micrófono, la ecualización y StreamPort. |

**Versión preliminar.** La compatibilidad depende del firmware y la conexión. Las pruebas físicas incluyen el K70 ISO con firmware 1.12.54, lecturas del ratón por LIGHTSPEED y lecturas de los auriculares a través de la base A50. Quedan pendientes el USB directo del ratón y varias operaciones de escritura. Consulta la [matriz de compatibilidad](COMPATIBILITY.md) antes de editar la memoria interna. Si se interrumpe la aplicación de varios ajustes del modo Juego, vuelve a conectar el teclado y revisa cada valor antes de reintentarlo.

[Guía de uso y CLI](GUIDE.md) · [Protocolo USB](PROTOCOL.md)

## Ejecutar

1. Abre [Versiones](https://github.com/kytos22/SPM/releases), elige una versión de **SPM** y descarga `spm-windows-x64.zip`. Extráelo en una carpeta con permiso de escritura y ejecuta `spm.exe`.
2. Conecta el teclado, el receptor del ratón o la base A50. Si otra aplicación está usando el dispositivo, ciérrala antes de buscarlo.
3. Abre **Dispositivos → Agregar dispositivo**, inicia la búsqueda y registra tu unidad. Selecciona su tarjeta para ver los ajustes. Pulsa **Ctrl+K** para buscar un control.

Elige **Español** en el menú **English / Español** de la esquina superior derecha. SPM guarda la preferencia en `spm-language.txt` junto al ejecutable. El idioma de la interfaz y la distribución física del teclado son independientes. La ayuda de la CLI se muestra en inglés y los ejemplos están en la [guía de uso](GUIDE.md).

En **Tema** puedes elegir **Automático**, **Claro** u **Oscuro** y seleccionar el color de acento. El modo automático sigue el tema de aplicaciones de Windows. SPM recuerda ambas preferencias y usa azul como acento inicial.

Si actualizas desde CKSM, SPM puede leer el vínculo guardado del teclado. Conserva `cksm-language.txt` junto al ejecutable nuevo para reutilizar ahí tu preferencia de idioma.

### Stream Deck

Instala el complemento `com.spm.peripherals.streamDeckPlugin` en Windows con Stream Deck 7.1 o posterior. Abre la compilación correspondiente de SPM y añade **Periféricos SPM → Estado del dispositivo** a una tecla. Elige el dispositivo y el dato en la configuración de esa tecla.

| Dispositivo | Datos disponibles en una tecla |
| --- | --- |
| ASTRO A50 (Gen 5) | Batería, estado de base o carga, conexión, volumen físico, mezcla de juego y voz |
| Familia PRO X SUPERLIGHT 2 | Batería, estado de carga, conexión, sensibilidad X e Y, tasa de sondeo, perfil integrado |
| Corsair K70 PRO TKL | Conexión, ranura integrada activa, sondeo efectivo, Modo Juego, brillo del teclado |

Las teclas de batería muestran una pila con relleno proporcional y el porcentaje exacto. El relleno pasa de azul a ámbar al llegar al 20 % y a rojo al llegar al 10 %. El relleno verde y el rayo indican carga o que los auriculares están en la base. El volumen de los auriculares y el brillo del teclado muestran una barra y su valor actual.

SPM actualiza los datos aproximadamente cada 15 segundos cuando hay al menos una tecla visible. Pulsa una tecla para solicitar una actualización. El complemento consulta SPM mientras la aplicación está abierta. El intercambio local contiene los valores que se muestran y omite los números de serie.

## Compilar

Usa Windows 11 x64, Rust estable 1.100.1 y el entorno de compilación C++ x64 de Visual Studio Build Tools con Windows SDK. Cargo consulta el registro para la primera compilación. Los binarios usan CRT estático y el controlador HID del sistema. El workspace mantiene fijadas las dependencias en Cargo.lock.

Cada ejecución de `Build.ps1` genera una versión con la base de `Cargo.toml`, la fecha y hora UTC y un sufijo único. Esa versión aparece en el título de la ventana, en `spm-cli.exe --version` y en `VERSION.txt` dentro del ZIP portable. Las compilaciones directas con Cargo se identifican con `+dev`.

```powershell
pwsh -File .\scripts\Test.ps1
pwsh -File .\scripts\Build.ps1
pwsh -File .\scripts\Run.ps1
pwsh -File .\scripts\Run.ps1 -Cli diagnose --probe
```

O directamente con Cargo:

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace
```

La aplicación usa eframe 0.37 con Glow, hidapi 2.6.7 con backend nativo Windows para descubrimiento y notificaciones, y windows-sys para los intercambios Win32 con plazos. No requiere iCUE, conexión a Internet, permisos de administrador ni un servicio para su uso normal. La detección de conexión consulta metadatos HID cada tres segundos y el trabajador pide redibujar cuando cambia el estado. Con el monitor activo se consulta el recorrido a un máximo nominal de 30 veces por segundo y se lee el último estado de pulsación notificado. El análisis de capturas es offline y se distribuye en la CLI.

| Crate | Responsabilidad |
| --- | --- |
| corsair-hid | Descubrimiento HID, identificación de colecciones, I/O Win32 y plazos |
| corsair-protocol | Informes Bragi, validación de respuestas y sesión |
| corsair-devices | Identidad K70, firmware, mapa regional, recorrido y lectura de memoria interna |
| corsair-profiles | JSON local versionado, validación y publicación sin sobreescritura |
| corsair-cli | Diagnóstico, monitor, dry-run y comparación de capturas |
| corsair-gui | Interfaz nativa, teclado interactivo y trabajador HID |

GitHub Actions comprueba el proyecto Rust y el plugin de Stream Deck. Las etiquetas de versión publican la aplicación portable, el plugin y el código fuente.

Consulta [CAPTURES.md](CAPTURES.md) para estudiar Device Memory Mode y [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) para las atribuciones.
