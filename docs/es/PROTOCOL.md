# Protocolo USB del K70 PRO TKL Hall Effect

[English](../../PROTOCOL.md) | Español

## Identidad y transporte

Objetivo cableado `1B1C:2B14` (*CORSAIR K70 PRO RGB TKL Magnetic Mechanical Gaming Keyboard*). ANSI, ISO y JIS comparten el PID en el código de HallJoy. La propiedad física `0x41` distingue ANSI = 1, ISO = 2, brasileño = 3 y JIS = 4. ISO identifica la geometría. Las leyendas en español se eligen en la aplicación. El SKU español oficial es CH-911911G-ES.

Windows enumera MI_00, MI_01, MI_02 y MI_03. La aplicación usa MI_01, Usage Page `0xFF42`, Usage ID `0x0001`, para intercambios Bragi de 257 bytes. El monitor también abre MI_02 para escuchar las notificaciones de pulsación en ISO. Cada acceso verifica que haya una sola colección candidata. HallJoy utiliza MI_01 para lectura analógica y OpenLinkHub escucha MI_02 en Linux. Los endpoints USB físicos se obtienen del descriptor de configuración o de la captura USB y se documentan por separado de los recursos Bragi, que también reciben el nombre *endpoint* en OpenLinkHub.

Descriptor USB y capacidades Win32 leídos en el teclado del usuario, firmware 1.12.54, región ISO. Tamaños de informe Win32 en bytes. Todos los endpoints de la tabla son de interrupción.

| Interfaz | Colecciones (Usage Page:Usage ID) | Informes Win32 entrada/salida/feature | Endpoints USB físicos y paquete máximo |
| --- | --- | --- | --- |
| MI_00 | `0001:0006`, `0001:0006`, `000C:0001` | 15/2/0, 16/2/0, 3/0/0 | `0x81` IN, 64 B |
| MI_01 | `FF42:0001` | 257/257/0 | `0x04` OUT y `0x84` IN, 256 B |
| MI_02 | `FF42:0002` | 65/0/0 | `0x83` IN, 64 B |
| MI_03 | `0001:0002` | 8/0/0 | `0x82` IN, 64 B |

El descriptor devolvió un valor bruto `bInterval = 4` en estos endpoints. La lectura de polling Bragi en esta unidad informó 1000 Hz. Los informes HID y el descriptor describen capas distintas.

Win32 utiliza 257 bytes de búfer para la interfaz de control. El byte 0 es la posición reservada para el ID, con valor 0. OpenLinkHub separa esta posición de los 256 bytes del informe. Las lecturas implementadas son peticiones `WriteFile` seguidas de `ReadFile` en la misma colección. Se accede en exclusiva y se vacía su cola al abrir. La sesión comprueba VID y PID dentro del protocolo y lee firmware y región. El cierre libera el handle HID. Las consultas no cambian de modo y no necesitan keep-alive ni un comando de salida. Tras un fallo de I/O o de encuadre se cierra la sesión, porque la respuesta no contiene número de secuencia. Los plazos son 250 ms por petición y 100 ms por instantánea C7, compartidos por la escritura y la lectura, más el tiempo que Windows tarde en cancelar y drenar una operación pendiente.

Referencias: [HallJoy, investigación de este modelo](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/docs/current/CORSAIR_K70_PRO_TKL_2026-11-07.md), [OpenLinkHub, implementación](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go), [Microsoft, colecciones HID](https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/top-level-collections), [SKU español](https://www.corsair.com/es/es/p/keyboards/ch-911911g-es/k70-pro-tkl-hall-effect-programmable-keyboard-es-ch-911911g-es).

## Informes de lectura implementados

Todos los comandos de la tabla usan MI_01, Report ID 0 y los offsets de búfer Win32. La petición comienza por `00 08 02 pp 00 ss`, seguida de ceros hasta 257 bytes. `pp` es la propiedad y `ss` un subcomando cuando se indica. La respuesta comienza por `00 00 02 00`, con estado en byte 3 y datos desde el byte 4. Se comprueban longitud, cabecera y estado. Los datos numéricos se leen little-endian. El uso de un informe OUT transporta una consulta y no modifica intencionalmente los ajustes.

| Propiedad | ss | Dirección y datos de respuesta | Evidencia y efectos |
| --- | --- | --- | --- |
| `11` VID | 0 | OUT → IN, u32 `1B1C` | HallJoy, comprobación de identidad |
| `12` PID | 0 | OUT → IN, u32 `2B14` | HallJoy, comprobación de identidad |
| `13` Firmware | 0 | OUT → IN, major u8, minor u8, build u16 | HallJoy y OpenLinkHub |
| `41` Región | 0 | OUT → IN, u32 | HallJoy y getter `getPhysicalKeyboardLayout` del Web Hub |
| `01` Polling | 0 | OUT → IN, código u32 1–7 | Getter Bragi publicado por PeriHub. Los 7 códigos están documentados por OpenLinkHub para este modelo |
| `C6` Calibración | 3, 2 | OUT → IN, u16 por sensor, límite inferior y superior respectivamente | HallJoy, una lectura inicial del inferior, una del superior y otra del inferior para detectar cambios |
| `C7` Instantánea | 0 | OUT → IN, u16 ADC de 14 bits por sensor | HallJoy, lecturas solo mientras el usuario activa el monitor |

### Estado digital de las teclas

En el K70 ISO con firmware 1.12.54, una sonda Rust abrió `MI_02` (`FF42:0002`, endpoint USB `0x83`) con iCUE cerrado. La sonda solo leyó informes. Recibió 16 notificaciones en la prueba de F8 y F9, con ocho pulsaciones y sus ocho liberaciones. Cada informe tiene 64 bytes de datos y comienza por `00 02`. El byte 10 del informe USB, contando desde cero, tomó los valores `02` para F8 y `04` para F9. Volvió a `00` al soltar la tecla. En un lector Win32 que conserva el byte inicial reservado para el Report ID, corresponde al offset 11. La correspondencia también coincide con los bits 65 y 66 del mapa ISO español de OpenLinkHub, contando desde el byte 2 de los datos USB. [Lector de OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go#L3435) · [Mapa ISO español](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/database/keyboard/k70protkl-es.json#L154).

El análisis de la imagen oficial 1.12.54, cargada desde `0x10000`, confirma que el manejador de `C7` en `0x2888E` copia las muestras de los sensores. La rama del getter genérico en `0x288F4` devuelve hasta cuatro bytes de propiedades, y el opcode `03` agrupa consultas a ese mismo getter. En el código USB, `0x11BE0` envía notificaciones de 64 bytes por el endpoint 3. La respuesta Bragi de 256 bytes se envía por el endpoint 4 desde `0x2F6B0`. Se ha confirmado el acceso al estado digital por `MI_02`. Una consulta equivalente en `MI_01` sigue sin identificar. [Catálogo oficial de firmware](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json).

Una segunda prueba leyó MI_01 y MI_02 simultáneamente. El bit 26 del mapa digital, máscara `04` en el byte USB 5, marcó W como pulsada entre dos muestras consecutivas de 1,9 y 2,0 mm. La tabla guardada de la ranura 1 indicaba 2,0 mm. Al soltar W despacio, el bit se limpió entre muestras de 1,8 y 1,7 mm. Los intervalos corresponden a la resolución y cadencia del monitor. Con W mantenida, dos pulsaciones completas de F8 alternaron solo el bit 65. El monitor usa este estado comunicado por el firmware y dibuja el recorrido analógico de forma independiente.

Una prueba posterior confirmó la pulsación y liberación de Fn sola en el byte USB 17, máscara `04` (bit 122 del mapa). Insert, Inicio y Re Pág se confirmaron en el byte USB 11, con máscaras `02`, `04` y `08`. El panel superior derecho del K70 contiene los botones de juego y multimedia y un dial giratorio. Bloq Despl es el atajo Fn+F1. [Manual del K70 PRO TKL](https://www.corsair.com/es/es/explorer/gamer/keyboards/k70-pro-tkl/).

Después de un ciclo de desconexión USB, la misma unidad indicó modo hardware (`03=1`). El lector de notificaciones no recibió Fn ni otras pulsaciones durante las pruebas controladas. CKSM puede mostrar las teclas normales mediante Windows Raw Input de las dos colecciones de teclado de MI_00. Compara la instancia del dispositivo y la colección y convierte los códigos de exploración a posiciones físicas.

La colección Consumer Control de MI_00 (`000C:0001`) devolvió informes Win32 `02 E9 00` y `02 EA 00` al girar el dial en modo volumen y `02 CD 00` para reproducir o pausar. El informe `02 00 00` indica el fin de la acción. Otros controles o atajos con la misma función pueden emitir el mismo informe. La consulta Bragi de la propiedad `E1` devolvió `0 → 1 → 0` tras pulsar dos veces el botón Juego. La GUI lee ese estado por MI_01 junto con el recorrido. [Tablas HID de USB-IF](https://usb.org/document-library/hid-usage-tables-17)

C6 y C7 se admiten en firmware 1.12.54. Tras los datos esperados se exige relleno cero. La calibración comprueba los endpoints de ADC de las posiciones magnéticas con mapa. Los tamaños de tabla son 63 registros en ANSI, 64 en ISO y 67 en JIS, con dos posiciones sin mapeo por región. Se usan las curvas de fábrica de HallJoy para obtener 41 niveles de recorrido nominal de 0 a 4 mm. El informe incluye posiciones simultáneas y el alcance se limita al mapa de fábrica.

## Candidatos de escritura y vacíos de evidencia

Los siguientes prefijos omiten el byte Win32 de ID 0 y el encabezado Bragi `08`. Son observaciones de código Linux, con destino MI_01, y no son rutas de escritura del configurador. El documento registra los parámetros identificables y los efectos que aún se deben medir.

| Comando / recurso observado | Argumentos y respuesta conocida | Alcance / condición |
| --- | --- | --- |
| `01 03 00 {01,02}` | SET del modo hardware/software | OpenLinkHub cambia de modo al iniciar y cerrar. El modo puede cambiar RGB y los ajustes activos |
| `12` | Keep-alive sin argumentos | OpenLinkHub cada 20 s en modo software. Faltan pruebas sobre su necesidad y efectos con perfiles internos |
| `01 01 00 rr` | SET del polling. Códigos 1→125, 2→250, 3→500, 4→1000, 5→2000, 6→4000, 7→8000 Hz | OpenLinkHub; solo se serializa para vista previa. Faltan captura y comprobación de persistencia y reenumeración |
| `0D 02 rr`, `06 02 …`, `05 01 02` | Abre recurso, escribe bloque y cierra. Recursos `32/38/33/39`, tipo de datos `30 00`, cantidad y tripletas de ID/estado/valor | OpenLinkHub para actuación primaria, reset y secundaria. Queda por determinar el efecto de cada campo en Windows, la lectura anterior y el guardado |
| `01 FB/FE/FF/FC 00 …` | Configuración FlashTap, claves y modo de prioridad | OpenLinkHub. Faltan lectura equivalente, soporte por firmware y alcance por perfil |
| `01 4A 00 mm`, `01 45 00 ee` | Máscara de bloqueos y habilitación. Bit 0 Win, 1 Alt+Tab, 2 Alt+F4 y 3 Shift+Tab | OpenLinkHub. Faltan lecturas, valores base y alcance de Game Mode |
| `0D 01 22`, `06 01 …`, `01 02 00 …` | Recurso de color, bloque de tipo `12 00`, brillo | OpenLinkHub. La secuencia implementada por ese proyecto sirve para iluminación controlada por el host |
| `0D 02 02`, `06 02 …`, `05 01 02` | Recurso de asignaciones. Bloque de longitud seguida de datos | OpenLinkHub. Queda por validar el formato de lectura, escritura y persistencia |
| Selección de perfil activo y commit desde el configurador | Secuencia y efectos secundarios pendientes | Corsair documenta 1 MB y hasta 5 perfiles. La lectura de las ranuras y una escritura observada con iCUE se documentan a continuación |

En el Web Hub consultado, `getActiveHardwareProfileIndex` usa la propiedad genérica `0x6E` y su gestor de perfiles lee un índice de ficheros con ID `0x000F`. El índice `0x000F` se confirmó en la captura de iCUE y en la lectura nativa.

Una prueba de lectura en 1.12.54 ISO, con iCUE cerrado, obtuvo estado correcto y valores `0x03=2`, `0x6E=0`, `0x45=0` y `0x4A=1`. Las propiedades candidatas de FlashTap devolvieron `0xFB=0`, `0xFC=1`, `0xFE=4` y `0xFF=7`. Falta un cambio controlado para correlacionar esos valores con el modo, el orden de perfil, los bloqueos y el resultado de la política FlashTap. El recurso volátil `0x003A` devolvió 560 bytes con cabecera `36 00 44`, 68 registros de 5 bytes y el registro `1A 00 14 0A 0A` para W. Queda por contrastar campo a campo al variar Rapid Trigger.

## Lectura nativa de la memoria interna

En el firmware 1.12.54 ISO, el configurador abre cada recurso con `08 0D 00 rr rr` (ID little-endian), consulta su tamaño con `08 09 00`, lee bloques sucesivos con `08 08 00` y cierra el handle con `08 05 01 00`. Los prefijos corresponden al informe USB de 256 bytes. Cada respuesta válida empieza por `00 <opcode> 00`. El tamaño se lee como un entero little-endian de 32 bits en el offset USB 5. Cada bloque aporta hasta 253 bytes a partir del offset 3. Se aplican límites por recurso y un plazo de 500 ms por petición.

`profiles list` sigue el índice hasta los cinco descriptores. Cada descriptor observado empieza por `1E F1`. La referencia a la actuación primaria está en el offset 24. El nombre comienza en el offset 32 y su longitud se lee en el offset 30. `actuation read --slot N` sigue esa referencia y devuelve las tripletas de tipo `30 00`. Tras restaurar W, la primera ranura devolvió 128 entradas y cada una de las otras cuatro devolvió 68. Estas cifras describen registros de la tabla, no el número de interruptores magnéticos presentes.

Para SET se espera en Bragi, genéricamente, la repetición del comando y un código de estado. El código Linux consultado usa la respuesta principalmente como confirmación de transporte. Una implementación de escritura necesita comprobar además contenido, estado, lectura posterior y persistencia después de un ciclo sin alimentación. El dry-run emite los bytes de una escritura de polling en stdout, con cualquier dispositivo desconectado.

## Captura de una escritura en la primera ranura

USBPcap registró el guardado de un preajuste que asignaba solo W a 1,9 mm en iCUE 5.54.46, con firmware 1.12.54, región ISO y endpoints `0x04` y `0x84`. Los offsets siguientes usan el informe USB de 256 bytes. Para usar el búfer Win32 se añade el byte inicial del Report ID.

| Observación en la captura | Evidencia |
| --- | --- |
| Índice de ranuras `0x000F` | 14 bytes. Empieza por `13 00 05 00`, seguido por cinco identificadores little-endian. En la unidad probada fueron `6D60`, `6D6B`, `6D76`, `6D81` y `6D8C`. |
| Descriptor de la ranura 1 `0x6D60` | iCUE escribió 74 bytes y releyó el mismo contenido. El descriptor referenció el recurso `0x6D69`. |
| Tabla primaria `0x6D69` | 387 bytes, cabecera `30 00 80` y 128 tripletas de identificador, estado y valor en décimas de mm. La única tripleta con valor distinto de `0x14` fue `1A 01 13`, correspondiente a W a 1,9 mm. |
| Operaciones observadas | `0C` y `0B` precedieron las escrituras de recursos. `0D 02` abrió el recurso, `09 02` consultó su estado, `06 02` y `07 02` escribieron los bloques, `08 02` leyó los bloques y `05 01 02` cerró el handle. iCUE reescribió varios recursos de la ranura además de la tabla primaria. |

Después de cerrar y volver a abrir iCUE, el teclado devolvió los 387 bytes de la tabla de prueba por `0x84`, con el mismo SHA-256 que en la escritura. Al restaurar el preajuste original, el orden de las tripletas varió. Comparando por identificador, el único cambio de estado o valor entre las dos tablas fue W, de `01 13` a `01 14`. Una tercera sesión releyó los 387 bytes de la tabla restaurada con su mismo SHA-256.

| Recurso `0x6D69` | SHA-256 de los 387 bytes escritos y releídos |
| --- | --- |
| W a 1,9 mm | `a506684a8338bdf2a4d00a0223c9caeb3f53bd63f3b44a4c29f7743ff0b703aa` |
| W restaurada a 2,0 mm | `ee79940c9872bd69912985051e7d6cfedd5389526fd49670b060df3d37865bce` |

En el segundo ensayo, iCUE guardó W a 1,9 mm y se cerró por completo. Se retiró el cable y Windows registró 4,99 s de ausencia y una nueva dirección USB, de 14 a 23. Antes de volver a abrir iCUE, una lectura directa desde Rust devolvió exactamente los 387 bytes recién guardados. USBPcap reconstruyó la misma tabla a partir de las respuestas del teclado. Se restauró W a 2,0 mm con iCUE y se confirmó el valor tras cerrarlo. Comparadas por identificador, las otras 127 entradas conservaron sus valores y estados.

| Segundo ensayo, recurso `0x6D69` | SHA-256 de los 387 bytes |
| --- | --- |
| W a 1,9 mm tras desconectar y reconectar | `05274ae46d030a9808d0bcc03c9f3ecbee10c7003d8d377f9d1cb05d0b89a07f` |
| W restaurada a 2,0 mm y releída con iCUE cerrado | `2fc47d84ecf6f3d88cecec45779e447bc7a7356f03db353441e260c5c807ef07` |

La prueba de persistencia anterior corresponde a una escritura de iCUE.

Una comparación de las capturas mostró que iCUE escribió los mismos 14 identificadores de recurso al guardar y al restaurar. Ocho recursos presentaron diferencias byte a byte. En la tabla primaria `0x6D69`, solo cambió W al comparar por identificador de tecla. En las tablas `0x6D6A`, `0x6D97` y `0x6D98`, solo cambió el orden de los registros. Las demás diferencias incluyen el descriptor de ranura y otros recursos. Las capturas aún no permiten identificar qué escrituras son imprescindibles para guardar el cambio.

En las dos capturas hubo respuestas de éxito al último bloque de escritura (`00 07 00`) y al cierre (`00 05 00`) de `0x6D69`. iCUE escribió después otros cinco recursos de la ranura, hasta llegar al descriptor `0x6D60`. Leyó y reescribió `0x0025`, reescribió el índice de ranuras `0x000F` con los mismos 14 bytes en ambas capturas, envió dos bloques de escritura por el identificador de apertura `01` y releyó el índice. En ese intervalo no aparece un código de operación exclusivo para confirmar el guardado. La respuesta al cierre por sí sola no determina cuándo se hace persistente la tabla actualizada.

## Prueba de escritura nativa en la ranura 1

Con el K70 PRO TKL ISO conectado por cable, firmware 1.12.54 e iCUE cerrado, una sonda local en Rust comprobó el descriptor y la tabla primaria completa contra la copia. Abrió el recurso existente `0x6D69` con el identificador `02`, confirmó sus 387 bytes, escribió dos bloques de 249 y 138 bytes y cerró el recurso. Cada solicitud recibió una respuesta de éxito. Solo cambió un byte, en el desplazamiento 311 contado desde cero. El valor de W pasó de `14` a `13` (de 2,0 a 1,9 mm).

La lectura inmediata coincidió con los 387 bytes propuestos. Windows detectó que el teclado estuvo ausente durante 7,21 segundos al desconectar y reconectar físicamente el USB. Una lectura nueva volvió a coincidir con la tabla propuesta. En este ensayo bastó con escribir el recurso primario existente y cerrarlo. La sonda no envió borrados, escrituras del descriptor o del índice, ni una solicitud independiente de confirmación. La versión pública de CKSM sigue en modo de solo lectura.

La sonda restauró los bytes originales con la misma secuencia. La lectura inmediata coincidió con la copia inicial. Windows midió 10,50 segundos de ausencia durante un segundo ciclo de USB. Tras la reconexión, tanto la sonda como el verificador de copias de CKSM confirmaron que los 387 bytes coincidían con la copia original.

| Estado de la tabla primaria | SHA-256 |
| --- | --- |
| Copia inicial, W a 2,0 mm | `2fc47d84ecf6f3d88cecec45779e447bc7a7356f03db353441e260c5c807ef07` |
| Prueba nativa, W a 1,9 mm | `fcacbf8996a3731f05b4918d070d1ed96a0dd7a6c98416d2f849b49ce84ce478` |

## Incidente OpenLinkHub #326

Se documentaron reinicios repetidos en una unidad ABS, incluso con el cable original y a 1000 Hz. Una unidad PBT con el mismo PID, sin pasar por iCUE, no reprodujo el síntoma. El autor reportó que un reset eliminó el fallo observado. Cable, cambios de endpoints, configuración anterior y perfil guardado se discutieron como hipótesis. El issue no aísla un paquete causal. Este configurador no reproduce el arranque de OpenLinkHub ni automatiza el reset.

El manual documenta que la combinación de reset borra perfiles internos. Consúltese [OpenLinkHub #326](https://github.com/jurkovic-nikola/OpenLinkHub/issues/326) y el [manual Corsair](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/).

Fuentes adicionales: [PeriHub / Bragi](https://github.com/hex-dump/perihub/blob/d0f51b13e5bb5a7c004ce6508284c48a660f5ca9/docs/protocols/corsair-bragi.md), [ckb-next #1119](https://github.com/ckb-next/ckb-next/issues/1119), [OpenRGB #5084](https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/5084), [catálogo oficial del firmware](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json) y [CORSAIR Web Hub](https://www.corsair.com/web-hub/) (bundle analizado con SHA-256 `3ac5e45206ec55cd677c21f938ea5524446a1e4554f91bdabe8b94dae6999b27`).
