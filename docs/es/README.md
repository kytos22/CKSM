# CKSM — Corsair Keyboard Standalone Manager

[English](../../README.md) | Español

CKSM es una aplicación de escritorio y una CLI portables para teclados Corsair, escritas en Rust para Windows 11 x64. El soporte inicial se centra en el **Corsair K70 PRO TKL Hall Effect** conectado por USB (`1B1C:2B14`). La lectura de memoria interna y de pulsaciones se verificó en la variante ISO con firmware `1.12.54`.

CKSM consulta identidad, firmware, distribución física, polling, recorrido magnético y actuación primaria guardada en cada ranura. La edición y el guardado en el teclado siguen en desarrollo. [Matriz de compatibilidad](COMPATIBILITY.md) · [Protocolo](PROTOCOL.md)

## Ejecutar

Extrae el paquete portable en una carpeta con acceso de escritura. Abre **cksm.exe** para usar el monitor, los perfiles locales y el diagnóstico. Conecta el teclado por cable y cierra iCUE, SignalRGB, OpenRGB o HallJoy si alguno tiene abierta su colección HID. El programa usa el controlador HID de Windows. [Descargar la última release](https://github.com/kytos22/CKSM/releases/latest)

Elige **Español** en el menú **English / Español** de la esquina superior derecha. CKSM guarda la preferencia en `cksm-language.txt` junto al ejecutable. El idioma de la interfaz y la distribución física del teclado son independientes. La ayuda de la CLI se muestra en inglés y los ejemplos de uso se incluyen abajo.

- **Leer del teclado** consulta firmware, distribución y polling. La detección de conexión es pasiva y funciona antes de pulsarlo.
- **Iniciar monitor** muestra el recorrido magnético con una barra e ilumina en ámbar la tecla pulsada. En ISO con firmware 1.12.54, CKSM usa Windows Raw Input del K70 cuando el firmware no envía sus informes de teclas. La fuente de Windows muestra las teclas que el K70 comunica al sistema operativo. Fn por sí sola requiere informes del firmware. Mantén Ctrl o Mayús para seleccionar varias teclas. La lectura continúa hasta detener el monitor o cerrar la ventana.
- **Juego** permanece verde mientras el modo Juego está activo. Su borde parpadea en ámbar cuando el teclado confirma que el modo se ha activado o desactivado. **Media** se ilumina brevemente al reproducir o pausar y **Dial** al cambiar el volumen o silenciarlo.
- **Perfiles → Leer ranuras** muestra las cinco ranuras y sus nombres. En **Actuación**, elige una ranura y pulsa **Leer actuación** para ver los valores guardados por nombre de tecla. Selecciona teclas en el dibujo para filtrar los resultados. Los registros sin correspondencia aparecen en **Registros de firmware sin asignar**. Detén el monitor antes de consultar la memoria.
- En **Actuación guardada**, introduce una nueva ruta JSON y pulsa **Exportar copia**. Las rutas relativas parten de la carpeta de `cksm.exe`. Usa **Abrir copia** para consultarla sin el teclado o **Verificar con el teclado** para cotejar la copia visible con una nueva lectura de su ranura. Haz clic en una tecla magnética activada en el dibujo ISO español y mueve el deslizador para previsualizar su nueva distancia. La vista previa se ejecuta en memoria e indica cuántos registros conservan su valor.
- **Exportar perfil** guarda la distribución elegida, la selección y una instantánea de diagnóstico opcional. Usa un archivo nuevo. **Cargar copia** carga ese JSON en la sesión local. Los botones de escritura al dispositivo aparecen desactivados.

Desde PowerShell, en la carpeta de los ejecutables:

```powershell
.\cksm-cli.exe list
.\cksm-cli.exe interfaces
.\cksm-cli.exe diagnose
.\cksm-cli.exe diagnose --probe
.\cksm-cli.exe info
.\cksm-cli.exe polling-rate read
.\cksm-cli.exe monitor-analog --seconds 10 --hz 20
.\cksm-cli.exe profiles list
.\cksm-cli.exe actuation read --slot 1
.\cksm-cli.exe actuation backup .\actuacion-ranura-1.json --slot 1
.\cksm-cli.exe actuation verify .\actuacion-ranura-1.json
.\cksm-cli.exe actuation preview .\actuacion-ranura-1.json --key W --tenths-mm 19
.\cksm-cli.exe profiles backup .\k70-diagnostico.json
.\cksm-cli.exe profiles restore .\k70-diagnostico.json
.\cksm-cli.exe dry-run polling-rate 8000
```

`actuation read` usa la primera ranura si se omite `--slot`. En el JSON, `tenths_mm` se expresa en décimas de milímetro y el identificador de W es `key_id: 26` (`0x1A`). La tabla se devuelve completa, con las posiciones adicionales que almacena el firmware. `rapid-trigger read` indica que su lectura sigue pendiente. `monitor-analog` imprime cambios y liberaciones. Con `--all` incluye todas las posiciones en cada muestra.

La copia de actuación guarda la identidad de la ranura y todos los registros de la tabla primaria en su orden original. La verificación compara una lectura nueva con la copia e indica si solo ha variado el orden de los registros. La vista previa abre el JSON local y propone un valor para una sola tecla, sin modificar el teclado ni el archivo de copia.

## Compilar

Usa Windows 11 x64, Rust estable 1.100.1 y el entorno de compilación C++ x64 de Visual Studio Build Tools con Windows SDK. Cargo consulta el registro para la primera compilación. Los binarios usan CRT estático y el controlador HID del sistema. El workspace mantiene fijadas las dependencias en Cargo.lock.

Cada ejecución de `Build.ps1` genera una versión con la base de `Cargo.toml`, la fecha y hora UTC y un sufijo único. Esa versión aparece en el título de la ventana, en `cksm-cli.exe --version` y en `VERSION.txt` dentro del ZIP portable. Las compilaciones directas con Cargo se identifican con `+dev`.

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

El workflow de GitHub Actions verifica y empaqueta en Windows. Una etiqueta `v*` publica el ZIP portable y el archivo fuente cuando el workflow se ejecuta en un repositorio de GitHub.

Consulta [CAPTURES.md](CAPTURES.md) para estudiar Device Memory Mode y [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) para las atribuciones.
