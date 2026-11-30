# Capturas para Device Memory Mode

[English](../../CAPTURES.md) | Español

Wireshark y USBPcap se usan únicamente para investigación. El configurador se ejecuta con el controlador HID original. Usa un perfil prescindible que ya exista y guarda los ajustes importantes de iCUE antes de comenzar. No pulses teclas ni introduzcas contraseñas mientras se captura. Conserva la captura completa localmente y comparte únicamente registros del endpoint de control que hayas revisado.

## Producir un par comparable

1. Cierra el configurador, SignalRGB, OpenRGB y HallJoy. Abre iCUE y toma nota de su versión, del firmware, de la distribución, de la ranura y del ajuste de partida.
2. En Wireshark, selecciona la interfaz USBPcap del controlador donde está conectado el K70. Para identificar sus direcciones, inicia una captura corta antes de conectar el teclado, localiza el descriptor de dispositivo `1B1C:2B14` y anota `usb.bus_id`, `usb.device_address` y los `bEndpointAddress` del descriptor de la interfaz 1. Usa la dirección nueva tras cada reconexión.
3. En Device Memory Mode, abre la misma ranura en cada ensayo. Graba una captura base sin cambios. En otra captura cambia un solo punto de actuación, por ejemplo W de 2,0 a 1,9 mm, y pulsa Guardar una sola vez. Anota los números de trama o el tiempo de la edición y del guardado.
4. Cierra iCUE, desconecta y reconecta el teclado y registra la nueva enumeración USB. Con iCUE aún cerrado, ejecuta `cksm-cli.exe actuation read --slot 1` para leer directamente la tabla guardada. Conserva el cambio hasta completar la lectura y la captura USB. Después restaura el valor original mediante iCUE, ciérralo y confirma la restauración con una segunda lectura directa.
5. Repite con el ajuste idéntico en modo software, si necesitas separar su tráfico del guardado de Device Memory Mode. Para comparar más parámetros, usa un nuevo par por ajuste.

W y su distancia de actuación son una primera prueba manejable. Antes de implementar otras operaciones, documenta por separado selección de ranura, lectura, cambio temporal, escritura persistente y lectura después de desconectar, así como las respuestas y cualquier reenumeración USB.

## Exportar y comparar

Ejemplo de PowerShell con bus y dirección ilustrativos. La unidad probada usó `0x04` OUT y `0x84` IN en MI_01. Exporta OUT e IN por separado. Si observas transferencias de control en otros endpoints, acota por interfaz y por etapa de la transferencia en Wireshark antes de exportar. Revisa que la columna de datos corresponda al informe completo y al mismo tipo de transferencia en ambas capturas.

```powershell
$filter = 'usb.bus_id == 1 && usb.device_address == 7 && usb.endpoint_address == 0x04'
$tsharkArgs = @('-Y', $filter, '-T', 'fields', '-E', 'header=y', '-E', 'separator=/t',
    '-E', 'occurrence=f', '-e', 'frame.number', '-e', 'usb.endpoint_address',
    '-e', 'usb.capdata', '-e', 'usbhid.data', '-e', 'data.data')
tshark -r .\antes.pcapng @tsharkArgs | Set-Content -Encoding utf8 .\antes.tsv
tshark -r .\despues.pcapng @tsharkArgs | Set-Content -Encoding utf8 .\despues.tsv
.\cksm-cli.exe capture compare .\antes.tsv .\despues.tsv --endpoint 0x04
```

La CLI informa tramas sin cambio, modificadas y exclusivas de cada captura. Devuelve offsets de base cero y los bytes anteriores y posteriores en decimal. Alinea por secuencia y reconoce una trama insertada o retirada cuando la siguiente coincide exactamente. Si iCUE generó tráfico de fondo distinto, acota el rango temporal a la acción y revisa la alineación en Wireshark. La herramienta analiza archivos locales y nunca transmite al dispositivo.

Registra para cada candidato la compilación de iCUE, firmware, región, dirección, interfaz, endpoint físico, Report ID, estructura, argumento, respuesta, fuente, nivel de verificación y cambio observado. Correlaciona una posible escritura con la lectura de la misma ranura después de desconectar. No ejecutes ni reproduzcas automáticamente los bytes de una captura.

[USBPcap](https://desowin.org/usbpcap/tour.html) · [Campos USB de Wireshark](https://www.wireshark.org/docs/dfref/u/usb.html) · [Campos HID de Wireshark](https://www.wireshark.org/docs/dfref/u/usbhid.html)
