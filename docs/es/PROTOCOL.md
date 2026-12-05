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

Una captura anterior devolvió `bInterval = 4` con un sondeo Bragi configurado a 1000 Hz. Con el sondeo base a 2000 Hz, Windows devolvió una conexión High Speed con cinco endpoints de interrupción activos, todos con `bInterval = 3`. En High Speed este valor anuncia un intervalo de servicio de 500 µs. **Diagnóstico → Conexión USB** lee la velocidad negociada y los endpoints activos a través del concentrador USB de Windows. El intervalo anunciado y los tiempos de llegada de informes a una aplicación se obtienen mediante comprobaciones distintas. [Descriptor USB de endpoint en Windows](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/usbspec/ns-usbspec-_usb_endpoint_descriptor) · [Información de conexión USB en Windows](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/usbioctl/ns-usbioctl-_usb_node_connection_information_ex)

Win32 utiliza 257 bytes de búfer para la interfaz de control. El byte 0 es la posición reservada para el ID, con valor 0. OpenLinkHub separa esta posición de los 256 bytes del informe. Las lecturas implementadas son peticiones `WriteFile` seguidas de `ReadFile` en la misma colección. Se accede en exclusiva y se vacía su cola al abrir. La sesión comprueba VID y PID dentro del protocolo y lee firmware y región. El cierre libera el handle HID. Las consultas no cambian de modo y no necesitan keep-alive ni un comando de salida. Tras un fallo de I/O o de encuadre se cierra la sesión, porque la respuesta no contiene número de secuencia. Los plazos son 250 ms por petición y 100 ms por instantánea C7, compartidos por la escritura y la lectura, más el tiempo que Windows tarde en cancelar y drenar una operación pendiente.

Referencias: [HallJoy, investigación de este modelo](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/docs/current/CORSAIR_K70_PRO_TKL_2026-11-07.md), [OpenLinkHub, implementación](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go), [Microsoft, colecciones HID](https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/top-level-collections), [SKU español](https://www.corsair.com/es/es/p/keyboards/ch-911911g-es/k70-pro-tkl-hall-effect-programmable-keyboard-es-ch-911911g-es).

## Informes de lectura implementados

Todos los comandos de la tabla usan MI_01, Report ID 0 y los offsets de búfer Win32. La petición comienza por `00 08 02 pp 00 ss`, seguida de ceros hasta 257 bytes. `pp` es la propiedad y `ss` un subcomando cuando se indica. La respuesta comienza por `00 00 02 00`, con estado en byte 3 y datos desde el byte 4. Se comprueban longitud, cabecera y estado. Los datos numéricos se leen little-endian. El uso de un informe OUT transporta una consulta y no modifica intencionalmente los ajustes.

| Propiedad | ss | Dirección y datos de respuesta | Evidencia y efectos |
| --- | --- | --- | --- |
| `11` VID | 0 | OUT → IN, u32 `1B1C` | HallJoy, comprobación de identidad |
| `12` PID | 0 | OUT → IN, u32 `2B14` | HallJoy, comprobación de identidad |
| `13` Firmware | 0 | OUT → IN, major u8, minor u8, build u16 | HallJoy y OpenLinkHub |
| `14` Versión del cargador de arranque | 0 | OUT → IN, mismo formato de versión que la propiedad `13` | `00 01 04 00` en el K70 con firmware 1.12.54 |
| `41` Región | 0 | OUT → IN, u32 | HallJoy y getter `getPhysicalKeyboardLayout` del Web Hub |
| `01` Polling | 0 | OUT → IN, código u32 1–7 | Getter Bragi publicado por PeriHub. Los 7 códigos están documentados por OpenLinkHub para este modelo |
| `C6` Calibración | 3, 2 | OUT → IN, u16 por sensor, límite inferior y superior respectivamente | HallJoy, una lectura inicial del inferior, una del superior y otra del inferior para detectar cambios |
| `C7` Instantánea | 0 | OUT → IN, u16 ADC de 14 bits por sensor | HallJoy, lecturas solo mientras el usuario activa el monitor |

### Estado digital de las teclas

En el K70 ISO con firmware 1.12.54, una sonda Rust abrió `MI_02` (`FF42:0002`, endpoint USB `0x83`) con iCUE cerrado. La sonda solo leyó informes. Recibió 16 notificaciones en la prueba de F8 y F9, con ocho pulsaciones y sus ocho liberaciones. Cada informe tiene 64 bytes de datos y comienza por `00 02`. El byte 10 del informe USB, contando desde cero, tomó los valores `02` para F8 y `04` para F9. Volvió a `00` al soltar la tecla. En un lector Win32 que conserva el byte inicial reservado para el Report ID, corresponde al offset 11. La correspondencia también coincide con los bits 65 y 66 del mapa ISO español de OpenLinkHub, contando desde el byte 2 de los datos USB. [Lector de OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go#L3435) · [Mapa ISO español](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/database/keyboard/k70protkl-es.json#L154).

El análisis de la imagen oficial 1.12.54, cargada desde `0x10000`, confirma que el manejador de `C7` en `0x2888E` copia las muestras de los sensores. La rama del getter genérico en `0x288F4` devuelve hasta cuatro bytes de propiedades, y el opcode `03` agrupa consultas a ese mismo getter. En el código USB, `0x11BE0` envía notificaciones de 64 bytes por el endpoint 3. La respuesta Bragi de 256 bytes se envía por el endpoint 4 desde `0x2F6B0`. Se ha confirmado el acceso al estado digital por `MI_02`. Una consulta equivalente en `MI_01` sigue sin identificar. [Catálogo oficial de firmware](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json).

Una segunda prueba leyó MI_01 y MI_02 simultáneamente. El bit 26 del mapa digital, máscara `04` en el byte USB 5, marcó W como pulsada entre dos muestras consecutivas de 1,9 y 2,0 mm. La tabla guardada de la ranura 1 indicaba 2,0 mm. Al soltar W despacio, el bit se limpió entre muestras de 1,8 y 1,7 mm. Los intervalos corresponden a la resolución y cadencia del monitor. Con W mantenida, dos pulsaciones completas de F8 alternaron solo el bit 65. El monitor usa este estado comunicado por el firmware y dibuja el recorrido analógico de forma independiente.

Una prueba posterior confirmó la pulsación y liberación de Fn sola en el byte USB 17, máscara `04` (bit 122 del mapa). Insert, Inicio y Re Pág se confirmaron en el byte USB 11, con máscaras `02`, `04` y `08`. El panel superior derecho del K70 contiene los botones de juego y multimedia y un dial giratorio. Bloq Despl es el atajo Fn+F1. [Manual del K70 PRO TKL](https://www.corsair.com/es/es/explorer/gamer/keyboards/k70-pro-tkl/).

Después de un ciclo de desconexión USB, la misma unidad indicó modo hardware (`03=1`). El lector de notificaciones no recibió Fn ni otras pulsaciones durante las pruebas controladas. SPM puede mostrar las teclas normales mediante Windows Raw Input de las dos colecciones de teclado de MI_00. Compara la instancia del dispositivo y la colección y convierte los códigos de exploración a posiciones físicas.

La colección Consumer Control de MI_00 (`000C:0001`) devolvió informes Win32 `02 E9 00` y `02 EA 00` al girar el dial en modo volumen y `02 CD 00` para reproducir o pausar. El informe `02 00 00` indica el fin de la acción. Otros controles o atajos con la misma función pueden emitir el mismo informe. La consulta Bragi de la propiedad `E1` devolvió `0 → 1 → 0` tras pulsar dos veces el botón Juego. La GUI lee ese estado por MI_01 junto con el recorrido. [Tablas HID de USB-IF](https://usb.org/document-library/hid-usage-tables-17)

C6 y C7 se admiten en firmware 1.12.54. Tras los datos esperados se exige relleno cero. La calibración comprueba los endpoints de ADC de las posiciones magnéticas con mapa. Los tamaños de tabla son 63 registros en ANSI, 64 en ISO y 67 en JIS, con dos posiciones sin mapeo por región. Se usan las curvas de fábrica de HallJoy para obtener 41 niveles de recorrido nominal de 0 a 4 mm. El informe incluye posiciones simultáneas y el alcance se limita al mapa de fábrica.

La sección **Diagnóstico** muestra los límites ADC de reposo y fondo y su diferencia para cada sensor del mapa. Reutiliza las lecturas C6 que valida el monitor de recorrido y conserva los valores exactos anteriores a la conversión. En la unidad ISO registrada, dos consultas seguidas devolvieron los mismos límites para los 62 sensores. Los rangos estuvieron entre 5391 y 6224 cuentas ADC. W devolvió 8258 en reposo y 14 150 al fondo, con un rango de 5892. Son los valores de calibración que informa el firmware. [Calibración del teclado en el manual de Corsair](https://www.corsair.com/us/es/explorer/gamer/keyboards/k70-pro-tkl/)

## Candidatos de escritura y vacíos de evidencia

Los siguientes prefijos omiten el byte Win32 de ID 0 y el encabezado Bragi `08`. Son observaciones de código Linux, con destino MI_01. La escritura de brillo verificada se documenta más abajo.

| Comando / recurso observado | Argumentos y respuesta conocida | Alcance / condición |
| --- | --- | --- |
| `01 03 00 {01,02}` | SET del modo hardware/software | OpenLinkHub cambia de modo al iniciar y cerrar. El modo puede cambiar RGB y los ajustes activos |
| `12` | Keep-alive sin argumentos | OpenLinkHub cada 20 s en modo software. Faltan pruebas sobre su necesidad y efectos con perfiles internos |
| `01 01 00 rr` | SET de la frecuencia de sondeo base. Códigos 1→125, 2→250, 3→500, 4→1000, 5→2000, 6→4000, 7→8000 Hz | Verificado en hardware ISO 1.12.54. Una sesión HID nueva confirma la frecuencia tras la reconexión |
| `0D 02 rr`, `06 02 …`, `05 01 02` | Abre recurso, escribe bloque y cierra. Recursos `32/38/33/39`, tipo de datos `30 00`, cantidad y tripletas de ID/estado/valor | OpenLinkHub lo usa para actuación primaria, secundaria y rearme. La prueba nativa que se documenta más abajo verificó la escritura persistente del recurso primario existente en ISO 1.12.54. |
| `01 FB/FE/FF/FC 00 …` | Configuración FlashTap, claves y modo de prioridad | OpenLinkHub. Faltan lectura equivalente, soporte por firmware y alcance por perfil |
| `01 4A 00 mm`, `01 45 00 ee` | Máscara de bloqueos y habilitación. Bit 0 Win, 1 Alt+Tab, 2 Alt+F4 y 3 Shift+Tab | Con `4A=1` y el modo Juego apagado, escribir `45` bloquea o recupera la tecla Win. SPM conserva la máscara configurada |
| `0D 01 22`, `06 01 …`, `01 02 00 …` | Recurso de color, bloque de tipo `12 00`, brillo | OpenLinkHub. La secuencia implementada por ese proyecto sirve para iluminación controlada por el host |
| `0D 02 02`, `06 02 …`, `05 01 02` | Recurso de asignaciones. Bloque de longitud seguida de datos | OpenLinkHub. Queda por validar el formato de lectura, escritura y persistencia |
| `01 6E 00 ii` | Selecciona la ranura interna activa. Se probaron los índices de base cero de `0` a `4` en modo hardware | La propiedad HID y el índice de descriptores internos son independientes |

En el Web Hub consultado, `getActiveHardwareProfileIndex` usa la propiedad genérica `0x6E` y su gestor de perfiles lee un índice de ficheros con ID `0x000F`. El índice `0x000F` se confirmó en la captura de iCUE y en la lectura nativa.

Una prueba de lectura en 1.12.54 ISO, con iCUE cerrado, obtuvo estado correcto y valores `0x03=2`, `0x6E=0`, `0x45=0` y `0x4A=1`. Las propiedades de FlashTap devolvieron `0xFB=0`, `0xFC=1`, `0xFE=4` y `0xFF=7`, que corresponden a desactivado, prioridad de la última tecla y A + D. Una captura del recurso volátil `0x003A` devolvió 560 bytes con cabecera `36 00 44`, 68 registros de cinco bytes y bytes sobrantes. El analizador de Corsair Web Hub asigna cada registro a ID de tecla, indicadores de modo, umbral de actuación, sensibilidad al pulsar y sensibilidad al soltar. Las distancias se expresan en décimas de milímetro. El bit 1 selecciona el modo continuo y prevalece sobre el bit 0, que habilita el modo normal. SPM leyó este formato en la tabla activa y en la ranura integrada 5. [Corsair Web Hub](https://www.corsair.com/web-hub)

## Ajustes de rendimiento nativos

En el firmware ISO 1.12.54, los siete valores de frecuencia de sondeo base se confirmaron mediante lecturas nuevas tras escribirlos en modo hardware. El teclado volvió a responder aproximadamente dos segundos después de cada escritura. El valor de 8000 Hz se mantuvo tras desconectar el USB y reconectarlo. SPM abre una conexión nueva, verifica que sea el mismo teclado y lee el valor solicitado después del reinicio.

Las escrituras en `E1` conmutaron el modo Juego. Durante la prueba, `45`, `4A`, `E5`, `EB` y `EF` conservaron sus valores. Con el modo Juego apagado y `4A=1`, escribir `45=1` bloqueó la tecla Win. El menú Inicio volvió a abrirse tras escribir `45=0`. Ambos ajustes se conservaron al desconectar y reconectar el USB con los dos activados.

La propiedad `E5` guarda la frecuencia de sondeo del modo Juego con los mismos códigos que la frecuencia base `01`. La propiedad `EF` habilita esa frecuencia independiente. SPM consulta el máximo admitido en `96`, que en este teclado devolvió el código `7` (8000 Hz). Con la base a 1000 Hz, cambiar la frecuencia del modo Juego activo entre 2000 y 4000 Hz reconectó el USB y dejó la base en 1000 Hz. Conmutar `EF` con el modo Juego activo también reconectó el teclado. Tras desconectar y reconectar el USB se conservaron los 1000 Hz de base, los 4000 Hz de Juego y la opción de frecuencia independiente activada. Estas pruebas verifican los ajustes del firmware y la reenumeración USB.

En la ranura 1 se ajustaron las dos frecuencias, el modo Juego, la habilitación de su frecuencia independiente y el bloqueo de Win. Los cinco valores se conservaron al recorrer las ranuras 2, 3, 4 y 5 y al regresar a la 1. En el firmware probado, las cinco ranuras internas comparten las propiedades nativas que usa SPM.

Las consultas adicionales coinciden con las de Corsair Web Hub. Los identificadores son de dos bytes en orden little-endian. `00E3` indica la iluminación fija, `00E4` el color BGR, `00EA` el brillo en décimas de porcentaje, `00EB` el bloqueo de Win de Juego, `00EE` la animación al cambiar de modo y `00FA` la actuación independiente. Del `0100` al `0104` se leen el ajuste de activación de FlashTap, la prioridad, el color BGR del indicador y los dos códigos de tecla. Con la ranura 5 activa y Modo Juego apagado, el teclado devolvió iluminación fija roja al 100 %, con bloqueo Win, animación y actuación independiente habilitados. FlashTap devolvió desactivado, A + D, prioridad de la última tecla y color del indicador `#FFBE00`. [Corsair Web Hub](https://www.corsair.com/web-hub/)

El recurso `0048` devuelve un bloque de actuación de Modo Juego de 14 bytes con cabecera `63 00`. Contiene un juego común de umbrales sin identificadores de tecla. Tras la cabecera vienen cuatro pares de estado y distancia en este orden, actuación principal, rearme principal, actuación secundaria y rearme secundario. El valor 1 activa el umbral. El teclado devuelve 0 para un umbral desactivado y Web Hub codifica ese estado como 2. Los cuatro últimos bytes guardan el modo de Rapid Trigger, la zona muerta de actuación y las sensibilidades de pulsación y liberación. Las distancias están en décimas de milímetro. La unidad ISO devolvió actuación y rearme principales a 2,0 y 1,9 mm, umbrales secundarios desactivados de 3,0 y 2,9 mm y Rapid Trigger activado con zona muerta de 1,0 mm y sensibilidades de 0,1 mm. En la misma lectura, W en la tabla activa tenía Rapid Trigger desactivado. La ranura 5 siguió activa con Modo Juego apagado. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [Modo Juego en el manual del K70 PRO TKL](https://www.corsair.com/us/es/explorer/gamer/keyboards/k70-pro-tkl/)

## Brillo RGB nativo y envío de color observado

Con firmware ISO 1.12.54, las consultas MI_01 de las propiedades `03` y `02` devolvieron modo hardware (`1`) y brillo (`800`, equivalente al 80 %). Una prueba local bajó el brillo a `600` y restauró `800` escribiendo la propiedad `02` con un valor de 16 bits little-endian. Las dos solicitudes devolvieron éxito. La consulta confirmó ambos valores y una sesión nueva de SPM confirmó la restauración al 80 % en modo hardware. SPM coteja el estado antes de escribir y verifica el nuevo valor al terminar.

La captura de restauración de iCUE también muestra que, al cambiar a modo software, abre el recurso de color `0x0022` con el identificador `01`. Entre las dos capturas hubo 2.951 pares de color confirmados con los códigos `06` y `07`. El primer bloque declara 395 bytes y empieza con el tipo `12 00`. Los dos últimos bytes de cada contenido reconstruido son cero. Las capturas confirman la estructura de los informes. Queda por asociar las teclas con las posiciones LED y validar el envío de color desde SPM.

## Guardado persistente del color estático

La referencia de dos bytes en el desplazamiento 12 del descriptor de la ranura apunta a un índice de iluminación de ocho bytes que empieza por `69 6C 01 00 08 00`. La última palabra identifica el efecto compilado. Con firmware ISO 1.12.54, dos guardados controlados desde iCUE con blanco y `#1269D4` en la ranura 5 produjeron el mismo efecto estático de 99 bytes excepto en los desplazamientos 8–10. Ahí se guardan azul, verde y rojo. Los primeros ocho bytes son `7E 20 01 00 00 00 01 FF`. El byte 11 indica los 87 identificadores de tecla que vienen a continuación.

Antes de guardar, SPM sigue los índices de iluminación de las cinco ranuras. Detiene el guardado si otra ranura comparte el recurso de destino o si no puede resolver uno de los índices. Luego vuelve a cotejar el efecto seleccionado, lo reescribe con la misma longitud y lee el bloque entero. En la prueba original cambiaron tres bytes y se obtuvo `#D4298E`. Tras 3,84 segundos sin conexión USB, la copia completa de la ranura coincidió con su lectura inmediata. Los LED mostraron el nuevo magenta en la ranura 5 y la copia de la ranura 1 siguió coincidiendo con la inicial.

El archivo de perfil de iCUE conserva los datos previos a la escritura de SPM. El firmware mostró el color nuevo desde el recurso compilado. Otro configurador podría usar el color de ese archivo para sustituir el efecto compilado cuando se guarde la ranura.

### Dos capas estáticas en una ranura interna

En el mismo teclado, el modo de memoria del dispositivo de iCUE guardó blanco en `4` y `E` sobre el fondo azul existente. Ambos colores seguían visibles tras salir de iCUE y desconectar y reconectar el teclado. La ranura 1 coincidió byte a byte con su copia.

El descriptor de la ranura 5 apuntaba a un índice de iluminación de 12 bytes, `69 6C 02 00 08 00 91 6D 08 00 92 6D`. Cada una de las dos entradas contiene la palabra `08 00` y el identificador de recurso en orden little-endian. El primer efecto tenía 14 bytes y usaba la misma cabecera estática y los mismos campos BGR que el de una sola capa, seguidos del contador `02` y de los identificadores `21 08` para `4` y `E`. El segundo efecto era el fondo azul de 99 bytes con su lista original de 87 teclas. El guardado también cambió referencias del descriptor y actualizó el archivo de perfil de iCUE.

SPM prepara hasta 19 capas estáticas sobre una base compatible de una sola capa. Comprueba los IDs nuevos con OPEN en sesiones separadas, crea cada recurso con `08 0B rr rr` y exige un tamaño de cero bytes antes de escribir. Lee y verifica los efectos y el índice nuevos antes de sustituir la referencia de iluminación de dos bytes en el descriptor de la ranura. Conserva el efecto y el índice originales para poder recuperar la ranura. El archivo de recuperación incluye los bytes del descriptor original y del propuesto y los IDs seleccionados. Un fallo durante la preparación puede dejar archivos sin enlazar. Las pruebas simuladas cubren esta secuencia. La captura de iCUE confirma CREATE en modo software. Falta probar en hardware la creación con SPM.

## Lectura nativa de la memoria interna

En el firmware 1.12.54 ISO, el configurador abre cada recurso con `08 0D 00 rr rr` (ID little-endian), consulta su tamaño con `08 09 00`, lee bloques sucesivos con `08 08 00` y cierra el handle con `08 05 01 00`. Los prefijos corresponden al informe USB de 256 bytes. Cada respuesta válida empieza por `00 <opcode> 00`. El tamaño se lee como un entero little-endian de 32 bits en el offset USB 5. Cada bloque aporta hasta 253 bytes a partir del offset 3. Se aplican límites por recurso y un plazo de 500 ms por petición.

`profiles list` sigue el índice hasta los cinco descriptores. Cada descriptor observado empieza por `1E F1`. La referencia a la actuación primaria está en el offset 24. El nombre comienza en el offset 32 y su longitud se lee en el offset 30. `actuation read --slot N` sigue esa referencia y devuelve las tripletas de tipo `30 00`. Tras restaurar W, la primera ranura devolvió 128 entradas y cada una de las otras cuatro devolvió 68. Estas cifras describen registros de la tabla, no el número de interruptores magnéticos presentes.

### Cambiar el nombre de un perfil guardado

Corsair Web Hub codifica el nombre en UTF-8 a partir del byte 32, guarda su longitud en el offset 30 y añade un byte NUL. También actualiza el indicador de versión de cuatro bytes del offset 2. SPM guarda una copia del descriptor original y comprueba la ranura antes de reescribir el mismo recurso. La escritura coteja la longitud original y declara la nueva en una única operación WRITE_BEGIN. SPM conserva las referencias anteriores al nombre y todos los bytes posteriores al terminador. Verifica el descriptor y las referencias de las ranuras en una sesión nueva. Las pruebas automatizadas cubren el cambio de tamaño y la relectura. Falta validar la escritura en el teclado físico. [Corsair Web Hub](https://www.corsair.com/web-hub/)

La referencia a la actuación secundaria está en el offset 26. Tras el nombre del perfil y su terminador NUL aparecen los identificadores little-endian del rearme principal, el rearme secundario y Rapid Trigger, en ese orden. Las tablas de actuación y rearme usan las tripletas `30 00`. La tabla guardada de Rapid Trigger usa el formato `36 00` de cinco bytes. El selector de origen de Rapid Trigger determina qué recurso lee SPM.

Web Hub usa el indicador de activación `0x0020` para la actuación secundaria en el registro de asignación de seis bytes. Usa las opciones `0x0061` para un destino de teclado y `0x0021` para un destino multimedia. SPM prepara la tabla de asignaciones actualizada y la enlaza en la ranura seleccionada. Así conserva la acción principal, el mapa de teclas original y las tablas de actuación. Las pruebas simuladas comprueban los recursos guardados. Queda por verificar el envío de la acción secundaria en el teclado físico y su persistencia tras reconectar. [Corsair Web Hub](https://www.corsair.com/web-hub/)

Los offsets 8 y 18 del descriptor enlazan el mapa de propiedades guardadas y los modos habilitados del dial. La cabecera `3D D4` del mapa va seguida de un contador little-endian y seis bytes por propiedad. SPM muestra los indicadores RGB conocidos por su identificador de propiedad. En la tabla del dial, `16 00` precede al contador little-endian. Cada modo contiene un byte de tipo, cuatro bytes de color en orden ABGR y el número de asignaciones, seguidos de seis bytes por asignación. Estos ajustes pertenecen al perfil guardado. El dial físico puede alternar entre sus modos guardados.

La propiedad `0x006C` guarda el índice del modo de dial, contado desde cero y en orden little-endian. Cada asignación ocupa seis bytes y contiene un evento, un byte reservado, una máscara de opciones y una referencia a un recurso de acción. Los eventos 0, 1 y 2 corresponden al giro horario, al giro antihorario y a soltar el dial. Estos recursos usan los mismos formatos que las asignaciones de tecla. SPM describe los modos de fábrica según el manual del K70. Queda por verificar el efecto de cambiar de modo en directo y la lectura de un perfil con acciones personalizadas en este modelo. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [Manual del K70 PRO TKL](https://www.corsair.com/es/es/explorer/gamer/keyboards/k70-pro-tkl/)

Las cinco ranuras del K70 registrado devolvieron el índice guardado 0 y los modos ordenados Volumen, Brillo y Desplazamiento vertical. Las listas de acciones personalizadas estaban vacías. La consulta directa de la propiedad `0x006C` devolvió el estado Bragi `0x05` en la unidad ISO con firmware 1.12.54.

Web Hub serializa las entradas activas con el nuevo recuento y escribe el recurso existente de la tabla del dial. SPM permite cambiar la lista de Volumen (`13`), Brillo (`1`), Desplazamiento vertical (`4`), Desplazamiento horizontal (`5`) y Zoom (`7`). Los dos últimos códigos proceden de Web Hub y el manual del K70 describe sus acciones. La lectura del teclado registrado devolvió los tres modos predeterminados. El guardado y la relectura de los modos opcionales se probaron con transporte simulado. SPM mantiene al menos un modo activo y ajusta el índice guardado al cambiar la lista. Si al reducir la tabla el índice anterior quedaría fuera de rango, SPM escribe y verifica primero el mapa de propiedades. Ambas escrituras usan los identificadores de recurso existentes y requieren una lectura vigente y recursos exclusivos del perfil. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [Manual del K70 PRO TKL](https://www.corsair.com/se/es/explorer/gamer/keyboards/k70-pro-tkl/)

Corsair Web Hub usa la propiedad `00CF` para el color del indicador de atajos Fn. La unidad verificada devolvió blanco `#FFFFFF` en los cinco mapas guardados. La consulta directa devolvió el estado `05` en modo hardware. [Corsair Web Hub](https://www.corsair.com/web-hub/)

Los mismos mapas guardan la máscara de atajos `004A` y las propiedades de FlashTap `00FB` (activación), `00FC` (prioridad), `00FE` y `00FF` (códigos de tecla). Los cuatro valores de FlashTap emplean la misma codificación que las consultas activas. En la lectura verificada, los cinco mapas devolvieron máscara 1, FlashTap desactivado, prioridad de la última tecla y A + D. Los valores coincidieron con la lectura activa de la ranura 5. Los mapas carecían de las propiedades de sondeo base `0001`, Modo Juego `00E1`, sondeo de Juego `00E5`, frecuencia de sondeo independiente `00EF` y estado de bloqueo Win `0045`. La máscara identifica qué atajo protege el bloqueo. La propiedad de bloqueo Win indica si está aplicado.

La propiedad `00FD` guarda el color del indicador FlashTap en orden BGR. El editor cambia los cinco registros en el mapa de uso exclusivo de la ranura, conserva su longitud y verifica todo el mapa y el descriptor. Los ajustes de Modo Juego son independientes. Los cambios de propiedades se hacen de uno en uno y se verifican en una conexión nueva. La actuación de Modo Juego reescribe el recurso `0048` con la misma longitud y verifica sus 14 bytes. Las pruebas simuladas cubren estas escrituras. La unidad registrada sirvió para confirmar las lecturas.

Para SET se espera en Bragi, genéricamente, la repetición del comando y un código de estado. El código Linux consultado usa la respuesta principalmente como confirmación de transporte. Una implementación de escritura necesita comprobar además contenido, estado, lectura posterior y persistencia después de un ciclo sin alimentación. El dry-run emite los bytes de una escritura de polling en stdout, con cualquier dispositivo desconectado.

El offset 6 del descriptor enlaza la tabla de asignaciones guardadas. Las ranuras 1 y 5 del K70 verificado devolvieron tablas vacías. De la 2 a la 4 devolvieron una referencia nula. A la cabecera `2D 00 00 00` le siguen grupos de posiciones de tecla y recursos de acción. Corsair Web Hub define tres formatos. El inspector acepta una tabla con datos cuando los formatos compatibles coinciden en sus referencias. Los tipos conocidos incluyen `0x30AC` para macros, `0x03AC` para texto y `0x076E` para reasignaciones. [Corsair Web Hub](https://www.corsair.com/web-hub/)

El guardado de reasignaciones simples usa la tabla de versión 2 compatible y el mapa de teclas `AF 0B` de 133 bytes enlazado desde el offset 14. Desactiva el bit 0 de la tecla de origen y conserva las demás opciones del mapa. Al restaurar la tecla original, vuelve a activar ese bit. SPM verifica los recursos nuevos antes de cambiar las dos referencias del descriptor y conserva el descriptor original en un archivo de recuperación local. La unidad física confirmó los dos formatos de perfil vacío. Las pruebas simuladas cubren las escrituras y los fallos durante la preparación. Falta validar la salida física de las teclas y la persistencia tras reconectar.

El grupo de origen y el mapa usan la posición física. Los modificadores ISO en las posiciones `69–6F` corresponden a los usos HID de teclado `E0–E6`. Para un destino de teclado se usa el tipo de acción `01`, con un contador y un byte de uso, y las opciones de asignación `41`. Para multimedia se usa el tipo `03`, un uso Consumer de 16 bits en little-endian y las opciones `61`. Por ejemplo, `E2` representa Alt izquierdo como acción de teclado y `00E2` representa Silenciar como acción multimedia. La distribución y las codificaciones proceden de Corsair Web Hub. Los cinco mapas de la unidad ISO registrada se leyeron para comprobar los indicadores de origen. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [Tablas de usos HID de USB-IF](https://usb.org/document-library/hid-usage-tables-17)

La consulta de iluminación guardada lee la cabecera `69 6C` del índice, el número de capas en orden little-endian y una lista ordenada de registros. Cada registro de cuatro bytes contiene los indicadores de activación y la referencia al recurso. En los efectos reconocidos, el recurso guarda el código del efecto, indicadores, velocidad, dirección, un byte reservado, los colores en orden ABGR y la lista de identificadores de tecla. Las capturas verificadas incluyen Acuarela `0x0022`, Ola de color `0x7BFF` y Color estático `0x207E`. Corsair Web Hub identifica las velocidades 3, 4 y 5 como lenta, media y rápida, y la dirección 4 como de izquierda a derecha. SPM muestra el código de los efectos desconocidos. [Corsair Web Hub](https://www.corsair.com/web-hub/)

El editor de animaciones usa las capas con indicadores de activación `08 00`. Arcoíris en espiral admite las direcciones 6 y 7 para giro horario y antihorario. Ola arcoíris y Ola de color admiten 1, 2, 4 y 5 para las cuatro direcciones cardinales. Lluvia conserva su dirección. En el formato de Acuarela con un color, SPM cambia la máscara de color aleatorio `0x02` y conserva la entrada de paleta y los demás indicadores. En Lluvia y Ola de color, el modo aleatorio usa `0x02` y cero entradas de paleta. El modo fijo usa `0x01` y dos entradas ABGR. SPM conserva los demás indicadores, los identificadores de tecla y el orden y alfa de las entradas existentes. [Corsair Web Hub](https://www.corsair.com/web-hub/)

### Sustituir la iluminación de una ranura

El selector genera un efecto de teclado completo con el orden de teclas y los formatos del K70 PRO TKL ISO 1.12.54. Color estático y Acuarela usan 87 identificadores LED. Arcoíris en espiral, Lluvia, Ola arcoíris y Ola de color usan el mapa de animación con 93 identificadores. SPM prepara y verifica el efecto y un índice `69 6C 01 00 08 00`, y luego sustituye los bytes 12–13 del descriptor de la ranura por el ID del nuevo índice. Abre otra sesión de control para verificar la ranura y las demás referencias de iluminación.

Web Hub serializa Cambio de color como `0xA5FA` y Pulso de color como `0xAD4F`. Ambos ofrecen los códigos de velocidad 3–5. El modo aleatorio usa cero entradas de paleta y el indicador `0x02`. El modo fijo usa dos colores ABGR y el indicador `0x01`. Al editar una capa, SPM conserva el byte de dirección guardado y la lista de teclas. Los efectos nuevos usan el mismo mapa de 93 identificadores que las animaciones de teclado completo observadas. Falta validar ese mapa para los dos efectos nuevos en el teclado físico. [Corsair Web Hub](https://www.corsair.com/web-hub/)

El archivo de recuperación incluye el descriptor y el índice anteriores. Los recursos anteriores siguen disponibles en el teclado. Si la única capa ya coincide byte a byte, SPM reutiliza los recursos existentes. Las pruebas automatizadas cubren la sustitución completa y el rechazo de lecturas obsoletas. Falta validar esta escritura en el teclado físico.

### Restaurar la iluminación guardada

Las copias de recuperación de versión 2 identifican el teclado registrado, la ranura y el recurso del descriptor, y guardan los bytes exactos del índice y los efectos originales. Antes de restaurar, SPM relee la ranura y verifica el índice y todos los efectos de la copia contra los recursos que conserva el teclado. Guarda la iluminación actual antes de cambiar la referencia de dos bytes en el descriptor de esa ranura. Comprueba el resultado y las referencias de las demás ranuras en una sesión de control nueva. La restauración reutiliza los recursos guardados.

Los archivos de versión 1 conservan los datos de diagnóstico. La restauración automática requiere una copia de versión 2. La escritura de restauración se verifica con un transporte simulado.

Si la longitud del efecto se mantiene, SPM guarda sus bytes y escribe sobre el recurso existente. Si cambia el número de entradas, prepara un efecto nuevo y una copia del índice de iluminación. Tras comprobar ambos recursos, cambia la referencia del descriptor y verifica la ranura completa, los recursos originales y las referencias de las demás ranuras.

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

La lectura inmediata coincidió con los 387 bytes propuestos. Windows detectó que el teclado estuvo ausente durante 7,21 segundos al desconectar y reconectar físicamente el USB. Una lectura nueva volvió a coincidir con la tabla propuesta. En este ensayo bastó con escribir el recurso primario existente y cerrarlo. La GUI utiliza la misma ruta, comprueba a qué ranura pertenece el recurso y sus bytes actuales, y verifica la tabla completa. Las pruebas con transporte simulado ejercitan el protocolo que utiliza el editor.

La sonda restauró los bytes originales con la misma secuencia. La lectura inmediata coincidió con la copia inicial. Windows midió 10,50 segundos de ausencia durante un segundo ciclo de USB. Tras la reconexión, tanto la sonda como el verificador de copias de SPM confirmaron que los 387 bytes coincidían con la copia original.

| Estado de la tabla primaria | SHA-256 |
| --- | --- |
| Copia inicial, W a 2,0 mm | `2fc47d84ecf6f3d88cecec45779e447bc7a7356f03db353441e260c5c807ef07` |
| Prueba nativa, W a 1,9 mm | `fcacbf8996a3731f05b4918d070d1ed96a0dd7a6c98416d2f849b49ce84ce478` |

## Incidente OpenLinkHub #326

Se documentaron reinicios repetidos en una unidad ABS, incluso con el cable original y a 1000 Hz. Una unidad PBT con el mismo PID, sin pasar por iCUE, no reprodujo el síntoma. El autor reportó que un reset eliminó el fallo observado. Cable, cambios de endpoints, configuración anterior y perfil guardado se discutieron como hipótesis. El issue no aísla un paquete causal. Este configurador no reproduce el arranque de OpenLinkHub ni automatiza el reset.

El manual documenta que la combinación de reset borra perfiles internos. Consúltese [OpenLinkHub #326](https://github.com/jurkovic-nikola/OpenLinkHub/issues/326) y el [manual Corsair](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/).

Fuentes adicionales: [PeriHub / Bragi](https://github.com/hex-dump/perihub/blob/d0f51b13e5bb5a7c004ce6508284c48a660f5ca9/docs/protocols/corsair-bragi.md), [ckb-next #1119](https://github.com/ckb-next/ckb-next/issues/1119), [OpenRGB #5084](https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/5084), [catálogo oficial del firmware](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json) y [CORSAIR Web Hub](https://www.corsair.com/web-hub/) (bundle analizado con SHA-256 `3ac5e45206ec55cd677c21f938ea5524446a1e4554f91bdabe8b94dae6999b27`).
