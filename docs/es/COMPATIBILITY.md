# Matriz de compatibilidad

[English](../../COMPATIBILITY.md) | Español

Esta entrega admite y enumera el modelo cableado `1B1C:2B14` en Windows 11 x64. Las marcas de evidencia distinguen observaciones del código upstream y resultados físicos de este ejecutable. La evidencia de HallJoy corresponde a su aplicación.

| Función | Estado y alcance |
| --- | --- |
| Identificación VID/PID por USB y colecciones HID | Verificada físicamente: Windows detectó `1B1C:2B14` y MI_01 `FF42:0001` |
| Identidad Bragi y versión de firmware | Verificada físicamente con esta CLI: `1B1C:2B14`, firmware 1.12.54, ISO |
| ANSI, ISO, JIS y colores/teclas ABS/PBT | Mismo PID según HallJoy y los informes disponibles. Se presupone solo para la interfaz y el firmware comprobados. Región por `0x41`; capuchones y leyendas no se detectan por el PID |
| ISO español | Geometría, leyendas y selección múltiple implementadas en la GUI |
| Recorrido analógico 1.12.54 | Verificada físicamente la lectura C6/C7 de 62 posiciones ISO en reposo y el recorrido, simultaneidad y liberación de W y A con esta CLI. ANSI y JIS siguen pendientes de validación física |
| Estado digital de pulsación 1.12.54 ISO | Verificados físicamente F8, F9, W, Fn, Insert, Inicio y Re Pág por MI_02. W y F8 se distinguen en pulsación simultánea. El dibujo representa los controles superiores Juego, Media y Dial. Sus acciones se validan aparte |
| Región 3 y otros firmwares para C6/C7 | No soportados en esta versión |
| Lectura de polling | Verificada físicamente con esta CLI: 1000 Hz configurados |
| Ajustar polling hasta 8000 Hz | Verificada mediante código fuente existente para la trama Linux. Vista dry-run disponible. Escritura pendiente de validación física |
| Lectura de actuación primaria | Tabla por tecla en las cinco ranuras del firmware 1.12.54 ISO. Verificada la correspondencia de W a 1,9 y 2,0 mm |
| Ajuste de actuación global, individual y por grupos | Guardado en la primera ranura efectuado con iCUE. Escritura desde el configurador pendiente de validación |
| Rapid Trigger, sensibilidad de pulsación/liberación, reset, Dual Actuation | Pendiente de ingeniería inversa y validación de sus límites en el firmware |
| FlashTap/SOCD | Tramas candidatas en código Linux. Pendiente de validar lectura, edición y comportamiento |
| Game Mode y bloqueo Win | Tramas candidatas en código Linux. Pendiente de validar por firmware y perfil |
| RGB individual, estático, brillo y efectos software | Escritura de color y brillo documentada en Linux. Implementación en Windows pendiente |
| Efectos RGB hardware, velocidad, dirección y previsualización | Pendiente de ingeniería inversa para programación y ciclo de vida |
| Asignaciones de teclas | Candidato de escritura en Linux. Lectura y aplicación pendientes |
| JSON local, exportación, importación y copia parcial de identidad/polling | Implementado y probado de forma automatizada |
| Lista de ranuras de memoria interna | Lectura del índice y los nombres en la GUI y en la CLI, firmware 1.12.54 ISO |
| Persistencia de actuación | El cambio que guardó iCUE en ranura 1 se confirmó desde Rust con iCUE cerrado tras desconectar y reconectar el cable. La restauración a 2,0 mm se verificó por lectura directa |
| Perfil activo, copias completas, restauración y escritura desde el configurador | Pendientes de validación e implementación |
| Otros teclados, controladores virtuales y receptores | No soportados |

Corsair especifica 61, 62 o 65 teclas magnéticas en ANSI, ISO o JIS. Las 23 teclas mecánicas restantes no tienen lectura de profundidad. Para el rango de actuación, Corsair anuncia pasos de 0,1 mm entre 0,1 y 4,0 mm en firmware actualizado y recomienda un rango más estrecho de 0,3 a 3,6 mm. Los ajustes de Game Mode pueden prevalecer sobre los del perfil y el manual describe diferencias entre revisiones. [Manual oficial](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/) · [HallJoy, prueba ISO](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/docs/current/CORSAIR_K70_PRO_TKL_2026-11-07.md)

## Prueba con hardware

La unidad ISO conectada el 29 de noviembre de 2026 respondió a 20 consultas consecutivas de recorrido a 10 Hz, con 62 posiciones calibradas y cero recorrido en la primera muestra de reposo. Se amplió la prueba de reposo a 1094 muestras en 55 segundos y la CLI volvió a abrir el handle tras cerrar el monitor.

En una prueba de movimiento de 60 segundos a 20 Hz, la CLI recibió 1193 muestras válidas. W llegó a 4,0 mm y se observó una secuencia de 61 muestras consecutivas de recorrido parcial. A llegó a 3,8 mm. Hubo 46 muestras simultáneas de W y A activas. Ambas terminaron en 0,0 mm. La desconexión durante el monitor se cubrió con transporte simulado.

El 30 de noviembre se verificaron seis colecciones HID, identidad ISO 1.12.54, polling configurado de 1000 Hz, nombres de las cinco ranuras y actuación de W en 2,0 mm en las cinco. La exportación de una instantánea local y su carga en la CLI devolvieron el mismo JSON validado. Una sonda experimental leyó propiedades de FlashTap, bloqueo y un recurso candidato a Rapid Trigger. Sus cambios de comportamiento en hardware quedan por contrastar.

1. Ejecuta `diagnose`: comprueba una candidata de control y que la configuración del teclado sigue funcionando normalmente.
2. Ejecuta `diagnose --probe`: anota firmware, región y polling, sin iniciar iCUE durante la consulta.
3. Ejecuta `monitor-analog --seconds 15` y prueba pulsación lenta, semipulsación mantenida, dos teclas a la vez y liberación. Comprueba también una tecla mecánica.
4. Con el monitor activo, desconecta el cable. Deben desaparecer las muestras y el handle debe liberarse. Reconecta, comprueba la enumeración y vuelve a iniciar el monitor manualmente.
5. Cuando haya un método de guardado verificado, valida lectura posterior inmediata, cierre del programa, desconexión, apagado completo y lectura en otro equipo. Registra en cada paso el valor y el perfil activo.

No se debe iniciar una escritura basándose únicamente en un acuse del informe. El [procedimiento de captura](CAPTURES.md) explica cómo preparar evidencia reproducible de una escritura desde iCUE.
