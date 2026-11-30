# Capturing Device Memory Mode

English | [Español](docs/es/CAPTURES.md)

Wireshark and USBPcap are research tools. CKSM runs on the standard Windows HID driver. Use an existing profile that you can safely change and back up important iCUE settings first. Keep complete captures local. Share reviewed records from the control endpoint only. Avoid typing or entering passwords during capture.

## Capture a comparable pair

1. Close CKSM, SignalRGB, OpenRGB and HallJoy. Open iCUE and record its version, the firmware, the layout, the slot and the starting setting.
2. In Wireshark, select the USBPcap interface for the controller to which the K70 is connected. Start a short capture before connecting the keyboard. Find device descriptor `1B1C:2B14` and note `usb.bus_id`, `usb.device_address` and the interface 1 descriptor's `bEndpointAddress` values. Use the new address after each reconnection.
3. In Device Memory Mode, open the same slot for every trial. Record a baseline capture without making changes. In a separate capture, change one actuation point, such as W from 2.0 to 1.9 mm, and click Save once. Record the frame numbers or timestamps for the edit and save.
4. Close iCUE, unplug and reconnect the keyboard, then record the new USB enumeration. While iCUE is still closed, run `cksm-cli.exe actuation read --slot 1` to read the stored table directly. Retain the changed setting until the read and capture are complete. Restore the original value through iCUE, close it and confirm the result with a second direct read.
5. If you need to distinguish software-mode traffic from a Device Memory Mode save, repeat the same adjustment in software mode. Use a new capture pair for each additional setting.

W's actuation distance is a manageable first test. Before implementing other operations, record slot selection, reads, temporary changes, persistent writes and reads after reconnection. Note the responses and any USB re-enumeration.

## Export and compare

The sample below uses illustrative bus and device addresses. The tested unit used `0x04` OUT and `0x84` IN on MI_01. Export each direction separately. When control transfers appear on other endpoints, narrow by interface and transfer stage in Wireshark before exporting. Check that the data column contains the complete report and that both captures use the same transfer type.

```powershell
$filter = 'usb.bus_id == 1 && usb.device_address == 7 && usb.endpoint_address == 0x04'
$tsharkArgs = @('-Y', $filter, '-T', 'fields', '-E', 'header=y', '-E', 'separator=/t',
    '-E', 'occurrence=f', '-e', 'frame.number', '-e', 'usb.endpoint_address',
    '-e', 'usb.capdata', '-e', 'usbhid.data', '-e', 'data.data')
tshark -r .\before.pcapng @tsharkArgs | Set-Content -Encoding utf8 .\before.tsv
tshark -r .\after.pcapng @tsharkArgs | Set-Content -Encoding utf8 .\after.tsv
.\cksm-cli.exe capture compare .\before.tsv .\after.tsv --endpoint 0x04
```

The CLI reports unchanged and changed frames, as well as frames found only in one capture. It returns zero-based offsets and the previous and next byte values in decimal. It aligns reports by sequence and recognizes one inserted or removed frame when the following frame matches exactly. If background iCUE traffic differs, narrow the capture to the action and check alignment in Wireshark. The tool operates on local files only.

For each candidate, record the iCUE build, firmware, region, device address, interface, physical endpoint, Report ID, structure, argument, response, source, verification level and observed change. Correlate a possible write with a read from the same slot after reconnecting. Avoid automatically replaying capture bytes.

[USBPcap](https://desowin.org/usbpcap/tour.html) · [Wireshark USB fields](https://www.wireshark.org/docs/dfref/u/usb.html) · [Wireshark HID fields](https://www.wireshark.org/docs/dfref/u/usbhid.html)
