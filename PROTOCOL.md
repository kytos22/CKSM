# K70 PRO TKL Hall Effect USB protocol

English | [Español](docs/es/PROTOCOL.md)

## Identity and transport

The wired device identifies as `1B1C:2B14` (*CORSAIR K70 PRO RGB TKL Magnetic Mechanical Gaming Keyboard*). In HallJoy's implementation, ANSI, ISO and JIS share that PID. Property `0x41` identifies the physical layout. ANSI is 1, ISO is 2, Brazilian is 3 and JIS is 4. ISO selects the geometry, and SPM offers Spanish legends for that layout. Corsair's Spanish SKU is CH-911911G-ES.

Windows enumerates MI_00, MI_01, MI_02 and MI_03. SPM uses MI_01, Usage Page `0xFF42` and Usage ID `0x0001` for 257-byte Bragi exchanges. The monitor also opens MI_02 to receive digital key notifications on ISO. Each operation requires exactly one candidate collection. HallJoy reads analog samples on MI_01, and OpenLinkHub listens for MI_02 events on Linux. USB configuration descriptors and captures identify the physical endpoints. OpenLinkHub also calls Bragi resources *endpoints*, which this document records separately.

The table comes from the USB descriptors and Win32 capabilities of the tested ISO unit running firmware 1.12.54. Report sizes are in bytes. All listed endpoints are interrupt endpoints.

| Interface | Collections (Usage Page:Usage ID) | Win32 reports (input/output/feature) | Physical USB endpoints and maximum packet size |
| --- | --- | --- | --- |
| MI_00 | `0001:0006`, `0001:0006`, `000C:0001` | 15/2/0, 16/2/0, 3/0/0 | `0x81` IN, 64 B |
| MI_01 | `FF42:0001` | 257/257/0 | `0x04` OUT and `0x84` IN, 256 B |
| MI_02 | `FF42:0002` | 65/0/0 | `0x83` IN, 64 B |
| MI_03 | `0001:0002` | 8/0/0 | `0x82` IN, 64 B |

In an earlier capture the descriptors reported `bInterval = 4` while the Bragi polling setting was 1000 Hz. With the base setting at 2000 Hz, Windows later reported a High Speed connection with five active interrupt pipes, each at `bInterval = 3`. At High Speed this advertises a 500 µs service interval. **Diagnostics → USB connection** reads the negotiated speed and active pipes from the Windows hub and displays the advertised interval. The service interval is separate from application-level measurements of report arrival. [Windows USB endpoint descriptors](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/usbspec/ns-usbspec-_usb_endpoint_descriptor) · [Windows USB connection and pipe information](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/usbioctl/ns-usbioctl-_usb_node_connection_information_ex)

Win32 uses a 257-byte buffer for the control interface. Byte 0 is the reserved Report ID position and contains 0. OpenLinkHub treats this byte separately from the 256-byte report. Implemented reads call `WriteFile` and then `ReadFile` on the same collection. SPM opens it exclusively, clears its queue and reads the Bragi VID, PID, firmware and physical layout. Closing a session releases the HID handle. Reads require no mode change, keep-alive or exit command. After an I/O or framing error, SPM closes the session because replies carry no sequence number. Each request shares a 250 ms deadline between its write and read, with 100 ms for a C7 snapshot. Windows may need additional time to cancel and drain pending I/O.

[HallJoy model research](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/docs/current/CORSAIR_K70_PRO_TKL_2026-11-07.md) · [OpenLinkHub implementation](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go) · [Microsoft HID collections](https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/top-level-collections) · [Corsair Spanish SKU](https://www.corsair.com/es/es/p/keyboards/ch-911911g-es/k70-pro-tkl-hall-effect-programmable-keyboard-es-ch-911911g-es)

## Implemented read reports

These commands use MI_01, Report ID 0 and Win32 buffer offsets. The request begins with `00 08 02 pp 00 ss` and is zero-padded to 257 bytes. `pp` is the property and `ss` is the subcommand where applicable. A successful reply begins with `00 00 02 00`. Byte 3 is the status, and the data begins at byte 4. SPM checks length, header and status and decodes numeric fields as little-endian. The OUT report carries the query.

| Property | ss | Direction and reply data | Evidence |
| --- | --- | --- | --- |
| `11` VID | 0 | OUT → IN, u32 `1B1C` | HallJoy identity check |
| `12` PID | 0 | OUT → IN, u32 `2B14` | HallJoy identity check |
| `13` Firmware | 0 | OUT → IN, major u8, minor u8, build u16 | HallJoy and OpenLinkHub |
| `14` Bootloader version | 0 | OUT → IN, same version format as property `13` | `00 01 04 00` on K70 firmware 1.12.54 |
| `41` Physical layout | 0 | OUT → IN, u32 | HallJoy and the Web Hub `getPhysicalKeyboardLayout` getter |
| `01` Polling rate | 0 | OUT → IN, u32 code 1–7 | Bragi getter documented by PeriHub. OpenLinkHub documents all seven codes for this model. |
| `C6` Calibration | 3, 2 | OUT → IN, u16 per sensor, lower and upper bound respectively | HallJoy reads the lower bound, the upper bound and the lower bound again to detect changes. |
| `C7` Snapshot | 0 | OUT → IN, 14-bit ADC value stored as a u16 per sensor | HallJoy. SPM only reads these reports while monitoring is active. |

### Digital key state

On the tested ISO K70 running firmware 1.12.54, a Rust probe opened `MI_02` (`FF42:0002`, USB endpoint `0x83`) with iCUE closed and only read reports. It received 16 F8/F9 notifications, covering eight presses and eight releases. Each report has 64 data bytes and begins with `00 02`. Zero-based USB byte 10 was `02` for F8 and `04` for F9, and returned to `00` on release. A Win32 reader that keeps the leading Report ID byte sees offset 11. These values match bits 65 and 66 of the OpenLinkHub Spanish ISO map, which starts at USB data byte 2. [OpenLinkHub reader](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go#L3435) · [Spanish ISO map](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/database/keyboard/k70protkl-es.json#L154)

Analysis of the official 1.12.54 image loaded at `0x10000` confirmed that the `C7` handler at `0x2888E` copies sensor samples. The generic getter branch at `0x288F4` returns up to four property bytes, and opcode `03` batches queries to that getter. In the USB code, `0x11BE0` sends 64-byte notifications via endpoint 3, while `0x2F6B0` sends 256-byte Bragi responses via endpoint 4. MI_02 digital state is verified. An equivalent MI_01 query remains unidentified. [Official firmware catalog](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json)

A second test read MI_01 and MI_02 together. Bit 26, mask `04` in USB byte 5, reported W as pressed between consecutive 1.9 and 2.0 mm samples. Slot 1 stored a 2.0 mm actuation point. On a slow release, the bit cleared between samples of 1.8 and 1.7 mm. These intervals reflect the monitor's resolution and sampling cadence. With W held down, two F8 presses and releases toggled only bit 65. SPM draws the key state reported by the firmware independently of analog travel.

A later test verified Fn by itself on USB byte 17, mask `04` (bit 122 of the map). Insert, Home and Page Up were verified in USB byte 11 with masks `02`, `04` and `08`. The upper-right panel has Game Mode and Media buttons and a rotary dial. The Scroll Lock shortcut is Fn+F1. [K70 PRO TKL manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/)

After a USB power cycle the same unit reported hardware mode (`03=1`). The vendor listener saw no Fn or ordinary key events during the controlled tests. SPM can instead use Windows Raw Input from the two MI_00 keyboard collections for ordinary keys. It matches the device and collection instance and maps scan codes to physical key positions.

The MI_00 Consumer Control collection (`000C:0001`) returned Win32 reports `02 E9 00` and `02 EA 00` when turning the dial in volume mode, and `02 CD 00` for play/pause. A report of `02 00 00` clears the action. These actions can share a report with other physical controls or shortcuts that perform the same function. The Bragi getter for property `E1` reported `0 → 1 → 0` across two presses of the Game Mode button. The GUI reads this state on MI_01 alongside travel. [USB-IF HID Usage Tables](https://usb.org/document-library/hid-usage-tables-17)

The C6 and C7 implementations support firmware 1.12.54. They require zero padding after the expected data. Calibration checks the ADC bounds of the mapped magnetic positions. Table sizes are 63 for ANSI, 64 for ISO and 67 for JIS. Each layout has two unmapped positions. HallJoy's factory curves give 41 nominal travel levels from 0 to 4 mm. The reports include simultaneous positions and use the factory key map.

The **Diagnostics** page shows the raw rest and bottom ADC bounds and their difference for each mapped sensor. It uses the same validated C6 reads as the travel monitor and preserves the exact bounds before converting them to travel. On the registered ISO keyboard, two consecutive diagnostic reads returned identical values for all 62 sensors. The spans were 5391–6224 ADC counts. W returned 8258 at rest and 14150 at bottom, a span of 5892. These are stored calibration values read from the firmware. [Corsair hardware calibration description](https://www.corsair.com/us/en/explorer/gamer/keyboards/k70-pro-tkl/)

## Candidate writes and open questions

The following prefixes omit the Win32 Report ID byte and the Bragi `08` header. They come from Linux code targeting MI_01. The verified brightness write is documented separately below.

| Observed command or resource | Arguments and known response | Scope |
| --- | --- | --- |
| `01 03 00 {01,02}` | SET hardware/software mode | OpenLinkHub switches modes on startup and shutdown. The mode can affect RGB and active settings. |
| `12` | Keep-alive without arguments | OpenLinkHub sends it every 20 seconds in software mode. Its necessity and effects with onboard profiles still require testing. |
| `01 01 00 rr` | SET base polling rate. Codes 1→125, 2→250, 3→500, 4→1000, 5→2000, 6→4000, 7→8000 Hz | Hardware-verified on ISO 1.12.54. A fresh HID session confirms the new rate after reconnecting. |
| `0D 02 rr`, `06 02 …`, `05 01 02` | Open a resource, write a block and close it. Resources `32/38/33/39`, type `30 00`, count and ID/state/value triplets | OpenLinkHub uses this for primary actuation, reset and secondary actuation. A separate [Windows trial](#native-slot-1-write-trial) verified persistent writes to the existing primary resource on ISO 1.12.54. |
| `01 FB/FE/FF/FC 00 …` | FlashTap enablement, keys and priority | OpenLinkHub. Equivalent reads, firmware support and profile scope still require validation. |
| `01 4A 00 mm`, `01 45 00 ee` | Lock mask and enable state. Bit 0 Windows, 1 Alt+Tab, 2 Alt+F4 and 3 Shift+Tab | With mask `4A=1` and Game Mode off, writing `45` blocks or restores the Windows key. SPM preserves the configured mask. |
| `0D 01 22`, `06 01 …`, `01 02 00 …` | Color resource, type `12 00` block, brightness | OpenLinkHub uses this sequence for host-controlled lighting. |
| `0D 02 02`, `06 02 …`, `05 01 02` | Key assignment resource with a length-prefixed data block | OpenLinkHub. Read/write format and persistence require validation. |
| `01 6E 00 ii` | Select the active onboard slot. Zero-based indexes `0` to `4` were tested in hardware mode. | The HID property and onboard descriptor index are separate. |

In the reviewed Web Hub, `getActiveHardwareProfileIndex` uses generic property `0x6E`. The profile manager reads a file index with ID `0x000F`. Both the iCUE capture and a native read confirmed the index.

A read-only test on 1.12.54 ISO with iCUE closed returned successful statuses and `0x03=2`, `0x6E=0`, `0x45=0` and `0x4A=1`. FlashTap properties returned `0xFB=0`, `0xFC=1`, `0xFE=4` and `0xFF=7` for Off, last-key priority and A + D. A capture of volatile resource `0x003A` returned 560 bytes with header `36 00 44` and 68 five-byte records, followed by spare bytes. Corsair Web Hub's parser maps each record to key ID, mode flags, actuation threshold, press sensitivity and release sensitivity. Distances are in tenths of a millimeter. Flag bit 1 selects continuous mode and takes precedence over bit 0, which selects standard Rapid Trigger. SPM read this format from both the current live table and onboard slot 5. [Corsair Web Hub](https://www.corsair.com/web-hub)

## Native performance controls

On ISO firmware 1.12.54, all seven base polling rates were confirmed by fresh reads after writes in hardware mode. Readback became available about two seconds after each write. At 8000 Hz the setting survived a full USB disconnect and reconnect. SPM opens a fresh handle, verifies the same device and reads the requested value after the reset.

Writes to `E1` toggled Game Mode without changing `45`, `4A`, `E5`, `EB` or `EF` in the test. With Game Mode off and `4A=1`, writing `45=1` blocked the Windows key. Windows Start opened again after `45=0`. A USB power cycle with both controls enabled preserved both settings on the tested unit.

Property `E5` stores the Game Mode polling rate using the same codes as the base rate `01`. Property `EF` enables that override. SPM reads the maximum supported rate from `96`. On this keyboard it was code `7` (8000 Hz). With the base at 1000 Hz, changing the active Game Mode rate between 2000 and 4000 Hz caused a USB reconnect and left the base at 1000 Hz. Toggling `EF` while Game Mode was on also reconnected the keyboard. The base at 1000 Hz, Game Mode at 4000 Hz and enabled override all survived a full USB disconnect and reconnect. These results verify the firmware settings and USB re-enumeration.

The test set the base and Game Mode rates, Game Mode enable, override enable and Windows-key lock in slot 1. All five settings stayed the same in slots 2, 3, 4 and 5 and on returning to slot 1. On the tested firmware, the native properties exposed by SPM are shared across the five onboard slots.

Separate Game Mode reads match the Corsair Web Hub getters. The two-byte little-endian IDs are `00E3` (lighting override), `00E4` (BGR color), `00EA` (brightness in tenths of a percent), `00EB` (Win lock override), `00EE` (switch animation), `00FA` (actuation override), and `0100`–`0104` (FlashTap override, priority, BGR indicator color and two key codes). With slot 5 active and Game Mode off, the registered keyboard returned fixed red at 100%, with Win lock, switch animation and actuation overrides enabled. The FlashTap override was off and retained A + D, last-key priority and indicator color `#FFBE00`. [Corsair Web Hub](https://www.corsair.com/web-hub/)

Reading resource `0048` returned a 14-byte Game Mode actuation block, starting with `63 00`. It holds one set of thresholds with no key IDs. Four flag/distance pairs follow the header in primary actuation, primary reset, secondary actuation and secondary reset order. Flag 1 is enabled. The device returned 0 for disabled and Web Hub encodes 2 for disabled. The last four bytes hold Rapid Trigger flags, actuation deadzone, press sensitivity and release sensitivity. Distances are in tenths of a millimeter. The registered ISO unit returned primary actuation at 2.0 mm and reset at 1.9 mm, disabled secondary thresholds at 3.0/2.9 mm, and standard Rapid Trigger with a 1.0 mm deadzone and 0.1 mm sensitivity in both directions. In the same check, W in the live key table had Rapid Trigger off. Slot 5 stayed active and Game Mode stayed off. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [K70 PRO TKL Game Mode manual](https://www.corsair.com/us/en/explorer/gamer/keyboards/k70-pro-tkl/)

## Native RGB brightness and observed color streaming

On ISO firmware 1.12.54, MI_01 GET properties `03` and `02` returned hardware mode (`1`) and brightness (`800`, or 80%). A local trial set brightness to `600` and restored `800` using property `02` with a 16-bit little-endian value. Both SET replies returned success. The getter confirmed each value, and a fresh SPM session confirmed the restoration at 80% in hardware mode. SPM rereads and compares the state before writing and verifies the new value afterward.

The iCUE restore capture also opens color resource `0x0022` on handle `01` after switching to software mode. Across the save and restore captures, 2,951 acknowledged color pairs use opcodes `06` and `07`. The first block declares 395 bytes and starts with type `12 00`. The last two bytes of each reconstructed payload are zero. The captures establish packet framing. Mapping GUI keys to specific LED positions and validating live color from SPM are still pending.

## Persistent static RGB color

The slot descriptor's two-byte reference at offset 12 points to an eight-byte lighting index starting with `69 6C 01 00 08 00`. Its final word is the ID of the compiled effect. On firmware 1.12.54 ISO, controlled iCUE saves of white and `#1269D4` in slot 5 produced the same 99-byte static effect except at offsets 8–10. Those bytes store blue, green and red. The first eight bytes are `7E 20 01 00 00 00 01 FF`. Byte 11 is the count of 87 key IDs that follow.

Before saving, SPM follows the lighting indexes of all five slots. It stops if another slot shares the target resource or if it cannot resolve a lighting index. SPM then rechecks the selected effect, rewrites it at the same length and reads the whole block back. In the original trial, only three bytes changed, producing `#D4298E`. After the K70 was absent from USB for 3.84 seconds, the full slot snapshot matched its immediate readback. The physical LEDs showed the new magenta in slot 5, and the slot 1 snapshot still matched the initial backup.

The vendor profile archive remains as it was before the SPM write. The firmware displayed the new color from the compiled resource. Another configurator may use its archived color to replace the compiled effect when saving the slot.

The read-only lighting inspector accepts the layer index as `69 6C`, a little-endian layer count and an ordered array of entries. Each four-byte entry contains activation flags and a resource ID. Recognized effect resources contain the effect code, flags, speed, direction, one reserved byte, a color count, ABGR entries and a counted list of key IDs. The verified captures include Watercolor `0x0022`, Color Wave `0x7BFF` and Static Color `0x207E`. Corsair Web Hub identifies speed codes 3, 4 and 5 as slow, medium and fast, and direction code 4 as left to right. SPM reports an unsupported effect by its resource code without interpreting its parameters. [Corsair Web Hub](https://www.corsair.com/web-hub/)

The animation editor uses activation flags `08 00`. Spiral Rainbow accepts directions 6 and 7 for clockwise and counterclockwise. Rainbow Wave and Color Wave accept directions 1, 2, 4 and 5 for the four cardinal directions. Rain keeps its stored direction. In the one-color Watercolor format, SPM toggles the random-color mask `0x02` while keeping the palette entry and other flag bits. For Rain and Color Wave, random mode uses `0x02` and zero palette entries. Fixed mode uses `0x01` and two ABGR entries. SPM preserves the other flag bits, key IDs and existing palette entry order and alpha bytes. [Corsair Web Hub](https://www.corsair.com/web-hub/)

Edits of the same size replace the effect after backing up its bytes. Changing the number of palette entries stages a new effect and a copy of the slot's lighting index. SPM checks both resources before changing the descriptor's lighting reference, and verifies all selected-slot bytes, the original resources and the other slot links afterward.

### Replacing a slot's lighting

The effect picker generates a full-board preset using the K70 PRO TKL ISO 1.12.54 key order and parameter formats. Static Color and Watercolor address 87 LEDs. Spiral Rainbow, Rain, Rainbow Wave and Color Wave use the animation map with 93 key IDs. SPM stages the preset and a new `69 6C 01 00 08 00` index, verifies both, then replaces bytes 12–13 of the slot descriptor with the new index ID. It verifies the slot and the other lighting references after reconnecting its control session.

Web Hub serializes Color Shift as `0xA5FA` and Color Pulse as `0xAD4F`. Both offer speed codes 3–5. Random mode has zero palette entries and flag `0x02`. Fixed mode has two ABGR colors and flag `0x01`. SPM preserves the stored direction byte and key list when editing a layer. New presets use the same 93-ID map as the observed full-board animations. The key map for the two new presets still needs physical validation. [Corsair Web Hub](https://www.corsair.com/web-hub/)

The previous descriptor and index are recorded in the recovery file. The previous resources remain available on the keyboard. An identical one-layer effect reuses its existing resources. Automated tests cover complete replacement and stale snapshots. Physical verification of this write path is pending.

### Restoring onboard lighting

Version 2 recovery archives identify the registered keyboard, slot and descriptor resource and record the exact original lighting index and effect bytes. Before restoring, SPM rereads the slot and verifies the archived index and every effect against the resources still held by the keyboard. It saves the displaced lighting before switching the two-byte lighting reference in the current descriptor. It verifies the restored slot and the other slot references in a fresh control session. Restoring a matching copy reuses the saved resources.

Version 1 files contain diagnostic data. Automatic restore requires a version 2 archive. Verification of the restore write uses a simulated transport.

### Two static layers in one onboard slot

An iCUE Device Memory Mode save on the same keyboard stored white on `4` and `E` over the existing blue base. Both colors remained visible after iCUE exited and the keyboard was unplugged and reconnected. Slot 1 matched its backup byte for byte.

The slot 5 descriptor pointed to a 12-byte lighting index, `69 6C 02 00 08 00 91 6D 08 00 92 6D`. The two entries each contain the word `08 00` and a little-endian resource ID. The first effect was 14 bytes and used the same static header and BGR fields as the single-layer effect, followed by key count `02` and key IDs `21 08` for `4` and `E`. The second effect was the 99-byte blue base with its original 87-key list. The save also changed references in the descriptor and updated the vendor archive.

SPM can stage up to 19 static overlays for a compatible single-layer base. It checks each new ID with OPEN in a separate session, creates the resource with `08 0B rr rr`, and verifies a size of zero before writing. It reads and verifies the new effects and index before replacing the two-byte lighting reference in the slot descriptor. The original effect and index remain available for recovery. The recovery file contains the old and proposed descriptor bytes and the allocated IDs. A failure during staging can leave unreferenced files. The staged-write sequence is verified by simulated tests. The iCUE capture proves CREATE in software mode, and SPM creation in hardware mode still needs a physical test.

## Native onboard memory reads

On firmware 1.12.54 ISO, SPM opens each resource with `08 0D 00 rr rr` (little-endian ID), queries its size with `08 09 00`, reads successive blocks with `08 08 00` and closes the handle with `08 05 01 00`. These prefixes are for the 256-byte USB report. A valid response begins with `00 <opcode> 00`. The size is a 32-bit little-endian value at USB offset 5. Each block provides up to 253 bytes starting at offset 3. SPM enforces per-resource size limits and a 500 ms deadline for each request.

`profiles list` follows the index to five descriptors. Each observed descriptor begins with `1E F1`. Its primary actuation reference is at offset 24. The name begins at offset 32 and its length is at offset 30. `actuation read --slot N` follows that reference and returns the `30 00` triplets. After restoring W, slot 1 returned 128 records and each of the other four returned 68. These numbers count table records, which include entries beyond the physical magnetic switches.

The secondary actuation reference is at descriptor offset 26. The little-endian IDs for primary reset, secondary reset and Rapid Trigger follow the profile name and its NUL terminator, in that order. The actuation and reset tables use the `30 00` triplet format. The saved Rapid Trigger table uses the `36 00` five-byte format. Selecting a source in the Rapid Trigger page affects which resource SPM reads.

Web Hub uses activation flag `0x0020` for standard secondary actuation in the six-byte assignment record. It uses options `0x0061` for a keyboard target and `0x0021` for a media target. SPM stages the changed assignment table and relinks it in the selected slot. This retains the primary action, the original key map and the actuation tables. Simulated tests check the saved resources. Physical secondary key output and persistence after reconnecting remain to be verified. [Corsair Web Hub](https://www.corsair.com/web-hub/)

### Renaming an onboard profile

Corsair Web Hub encodes the name as UTF-8 from byte 32, writes its byte count at offset 30 and appends a NUL. Web Hub also refreshes the four-byte cookie at offset 2. SPM saves a copy of the original descriptor and checks the current slot before rewriting the same resource ID. The write checks the existing resource length and declares the new length in one WRITE_BEGIN operation. SPM preserves references before the name and the full suffix after it, then verifies the updated descriptor and the slot mappings in a fresh session. Automated tests cover resizing and readback. The physical rename remains to be verified. [Corsair Web Hub](https://www.corsair.com/web-hub/)

Descriptor offsets 8 and 18 link the saved property map and the enabled dial modes. The property map header is `3D D4`, followed by a little-endian count and six bytes per property. SPM reports known RGB indicators by property ID. In the dial table, `16 00` precedes a little-endian count. Each mode contains a type byte, four color bytes in ABGR order and an assignment count, followed by six bytes per assignment. These settings describe the saved profile. The physical dial can cycle through its stored modes.

Property `0x006C` in the property map stores a zero-based dial mode index in little-endian order. The six-byte dial assignment record contains one event byte, one reserved byte, a little-endian option mask and a little-endian action resource ID. Events 0, 1 and 2 correspond to clockwise rotation, counterclockwise rotation and dial release. Referenced resources use the same action formats as key assignments. The built-in mode descriptions in SPM follow the K70 manual. The live effect of changing the selected mode and the readout of populated custom dial actions on this model still need hardware verification. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [K70 PRO TKL manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/)

All five slots on the registered K70 used stored index 0 and the ordered mode list Volume, Brightness, Vertical Scrolling. Each reported an empty custom-action list. A direct property read of `0x006C` returned Bragi status `0x05` on ISO firmware 1.12.54.

Web Hub serializes the enabled entries with a new count and writes the existing dial table resource. SPM supports list changes for Volume (`13`), Brightness (`1`), Vertical Scrolling (`4`), Horizontal Scrolling (`5`) and Zoom (`7`). The last two mode codes come from Web Hub and their behavior is described in the K70 manual. The registered keyboard was read with the three default modes. The optional modes have simulated storage and readback coverage. SPM keeps at least one mode enabled and adjusts the saved index when the list changes. If shrinking the table would invalidate the old index, SPM writes and verifies the updated property map first. Both writes use the existing resource IDs and require an unchanged, unshared profile snapshot. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [K70 PRO TKL manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/)

Corsair Web Hub uses property `00CF` for the indicator color shown with Fn shortcuts. The verified unit returned white `#FFFFFF` from all five saved maps. Its direct getter returned status `05` in hardware mode. [Corsair Web Hub](https://www.corsair.com/web-hub/)

The same property maps contain shortcut mask `004A` and FlashTap properties `00FB` (enabled), `00FC` (priority), `00FE` and `00FF` (key codes). The four FlashTap values use the same encoding as the live getters. In the verified read, all five maps returned mask 1, FlashTap disabled, last-key priority and A + D, matching the live values with slot 5 active. The maps lacked base polling `0001`, Game Mode `00E1`, Game Mode polling `00E5`, polling override `00EF` and Win lock state `0045`. The shortcut mask identifies which shortcut the lock protects. The separate Win lock property reports whether it is engaged.

Property `00FD` contains the FlashTap indicator color in BGR order. The FlashTap editor changes the five records in the slot's existing exclusive property map, preserves its length and verifies the entire map and descriptor. Game Mode settings are independent. Scalar changes set one property at a time and verify it on a fresh handle. Game Mode actuation uses a separate same-length write of resource `0048` with exact 14-byte verification. These write flows are covered by simulated tests. The registered keyboard was used to verify reads.

Descriptor offset 6 links the saved assignment table. In the verified K70, slots 1 and 5 returned empty tables, and slots 2 through 4 returned a zero reference. The `2D 00 00 00` header precedes groups of key positions and action resources. The reviewed Corsair Web Hub code defines three layouts. The inspector accepts populated tables when the supported layouts agree on their references. Known action types include `0x30AC` macros, `0x03AC` text and `0x076E` remaps. [Corsair Web Hub](https://www.corsair.com/web-hub/)

The simple-remap writer uses the compatible version 2 table and the 133-byte `AF 0B` key map referenced at descriptor offset 14. It clears bit 0 for the selected source while preserving the other map options, and sets that bit when restoring the original key. It verifies the new resources before changing both descriptor references and retains the original descriptor in the local recovery file. The physical unit confirmed both empty-profile layouts. Transport tests verify the writes and the handling of an interrupted staging operation. Physical output and power-cycle persistence still need validation.

The source group and key map use the physical position. The ISO modifiers at positions `69–6F` correspond to keyboard HID usages `E0–E6`. For a single keyboard destination, the writer uses action type `01` with count and usage bytes and assignment options `41`. Media uses action type `03`, a little-endian 16-bit Consumer usage and assignment options `61`. For example, `E2` is Left Alt in a keyboard action and `00E2` is Mute in a media action. The layout and encodings come from Corsair Web Hub. The registered ISO unit's five key maps were read to confirm the source flags. [Corsair Web Hub](https://www.corsair.com/web-hub/) · [USB-IF HID Usage Tables](https://usb.org/document-library/hid-usage-tables-17)

A Bragi SET reply typically repeats the command and returns a status code. The reviewed Linux source primarily uses this to confirm transport. Before adding a write to SPM, verify response content and status, read the resulting setting back and check persistence after a full USB power cycle. The polling dry run prints the candidate request to stdout with or without a connected keyboard.

## Capturing a write to the first slot

USBPcap recorded iCUE 5.54.46 saving a preset that changed only W to 1.9 mm. The board ran firmware 1.12.54 with ISO layout and used endpoints `0x04` and `0x84`. These offsets refer to the 256-byte USB report. The Win32 buffer starts with an additional Report ID byte.

| Capture observation | Evidence |
| --- | --- |
| Slot index `0x000F` | 14 bytes starting with `13 00 05 00` and five little-endian IDs. The tested unit returned `6D60`, `6D6B`, `6D76`, `6D81` and `6D8C`. |
| Slot 1 descriptor `0x6D60` | iCUE wrote and read back 74 identical bytes. The descriptor references resource `0x6D69`. |
| Primary table `0x6D69` | 387 bytes, header `30 00 80` and 128 triplets containing ID, state and value in tenths of a millimeter. The only value other than `0x14` was `1A 01 13`, corresponding to W at 1.9 mm. |
| Observed operations | `0C` and `0B` preceded resource writes. `0D 02` opened the resource, `09 02` checked its status, `06 02` and `07 02` wrote blocks, `08 02` read them and `05 01 02` closed the handle. iCUE rewrote several slot resources in addition to the primary table. |

After closing and reopening iCUE, the keyboard returned the 387 test-table bytes on `0x84` with the same SHA-256 as the write. Restoring the original preset changed the order of the triplets. By ID, the only state or value change was W, from `01 13` to `01 14`. A third session read the restored 387-byte table with a matching SHA-256.

| Resource `0x6D69` | SHA-256 of the 387 bytes written and read |
| --- | --- |
| W at 1.9 mm | `a506684a8338bdf2a4d00a0223c9caeb3f53bd63f3b44a4c29f7743ff0b703aa` |
| W restored to 2.0 mm | `ee79940c9872bd69912985051e7d6cfedd5389526fd49670b060df3d37865bce` |

In a second trial, iCUE saved W at 1.9 mm and then exited completely. The cable was unplugged, and Windows recorded 4.99 seconds of absence and an address change from 14 to 23. Before reopening iCUE, Rust read exactly the 387 bytes that had been saved. USBPcap independently reconstructed the same table from device responses. iCUE restored W to 2.0 mm, and a direct read with iCUE closed confirmed the restoration. By ID, the other 127 records kept their state and value.

| Second trial, resource `0x6D69` | SHA-256 of the 387 bytes |
| --- | --- |
| W at 1.9 mm after reconnecting | `05274ae46d030a9808d0bcc03c9f3ecbee10c7003d8d377f9d1cb05d0b89a07f` |
| W restored to 2.0 mm and read with iCUE closed | `2fc47d84ecf6f3d88cecec45779e447bc7a7356f03db353441e260c5c807ef07` |

The persistence test above covers a write performed by iCUE.

An offline comparison found that iCUE wrote the same 14 resource IDs in both the save and restore captures. Eight resource payloads differed at the byte level. In the primary table `0x6D69`, only W changed after matching records by key ID. Tables `0x6D6A`, `0x6D97` and `0x6D98` differed only in record order. The remaining byte differences included the slot descriptor and other resources. These captures do not establish which writes are necessary for a minimal commit.

Both captures show successful replies to the final write block (`00 07 00`) and close (`00 05 00`) for `0x6D69`. iCUE then wrote five more slot resources, ending at descriptor `0x6D60`. It read and rewrote `0x0025`, rewrote the slot index `0x000F` with the same 14 bytes in both captures, sent a pair of write blocks on handle `01` and read the index back. The sequence shows no distinct commit opcode in that interval. The close reply alone does not establish when the updated table becomes durable.

## Native slot 1 write trial

On the wired ISO K70 PRO TKL with firmware 1.12.54 and iCUE closed, a local Rust probe checked the live descriptor and the full primary table against the backup. It opened the existing resource `0x6D69` on handle `02`, confirmed the length of 387 bytes, wrote blocks of 249 and 138 bytes, and closed the handle. Each request received a successful reply. The only modified byte was at zero-based offset 311, where the value for W changed from `14` to `13` (2.0 to 1.9 mm).

The immediate read matched all 387 proposed bytes. Windows then observed the keyboard absent for 7.21 seconds during a physical USB disconnect and reconnect. A fresh read matched the proposed bytes again. Writing the existing primary resource and closing its handle was sufficient in this trial. The GUI uses the same primary-resource path with ownership and expected-byte checks, then verifies the complete table. Automated transport tests exercise the GUI writer's underlying protocol.

The probe restored the original bytes with the same sequence. The immediate read matched the original backup. Windows measured 10.50 seconds of device absence during a second USB cycle, after which both the probe and SPM's backup verifier confirmed an exact match with the original 387 bytes.

| Primary table state | SHA-256 |
| --- | --- |
| Baseline, W at 2.0 mm | `2fc47d84ecf6f3d88cecec45779e447bc7a7356f03db353441e260c5c807ef07` |
| Native trial, W at 1.9 mm | `fcacbf8996a3731f05b4918d070d1ed96a0dd7a6c98416d2f849b49ce84ce478` |

## OpenLinkHub issue #326

A report describes repeated reboots on an ABS unit, including with the original cable and at 1000 Hz. Another PBT unit with the same PID and no prior iCUE setup did not reproduce the behavior. The author reported that a reset cleared the issue. The cable, endpoint changes, prior configuration and the stored profile were discussed as hypotheses. The report did not isolate a specific packet. [OpenLinkHub #326](https://github.com/jurkovic-nikola/OpenLinkHub/issues/326)

SPM uses its own startup sequence. A factory reset deletes onboard profiles and must be performed manually. [Corsair manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/)

[PeriHub Bragi documentation](https://github.com/hex-dump/perihub/blob/d0f51b13e5bb5a7c004ce6508284c48a660f5ca9/docs/protocols/corsair-bragi.md) · [ckb-next #1119](https://github.com/ckb-next/ckb-next/issues/1119) · [OpenRGB #5084](https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/5084) · [Official firmware catalog](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json) · [Corsair Web Hub](https://www.corsair.com/web-hub/) (reviewed bundle SHA-256 `3ac5e45206ec55cd677c21f938ea5524446a1e4554f91bdabe8b94dae6999b27`)
