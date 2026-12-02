# K70 PRO TKL Hall Effect USB protocol

English | [Español](docs/es/PROTOCOL.md)

## Identity and transport

The wired device identifies as `1B1C:2B14` (*CORSAIR K70 PRO RGB TKL Magnetic Mechanical Gaming Keyboard*). In HallJoy's implementation, ANSI, ISO and JIS share that PID. Property `0x41` identifies the physical layout. ANSI is 1, ISO is 2, Brazilian is 3 and JIS is 4. ISO selects the geometry, and CKSM offers Spanish legends for that layout. Corsair's Spanish SKU is CH-911911G-ES.

Windows enumerates MI_00, MI_01, MI_02 and MI_03. CKSM uses MI_01, Usage Page `0xFF42` and Usage ID `0x0001` for 257-byte Bragi exchanges. The monitor also opens MI_02 to receive digital key notifications on ISO. Each operation requires exactly one candidate collection. HallJoy reads analog samples on MI_01, and OpenLinkHub listens for MI_02 events on Linux. USB configuration descriptors and captures identify the physical endpoints. OpenLinkHub also calls Bragi resources *endpoints*, which this document records separately.

The table comes from the USB descriptors and Win32 capabilities of the tested ISO unit running firmware 1.12.54. Report sizes are in bytes. All listed endpoints are interrupt endpoints.

| Interface | Collections (Usage Page:Usage ID) | Win32 reports (input/output/feature) | Physical USB endpoints and maximum packet size |
| --- | --- | --- | --- |
| MI_00 | `0001:0006`, `0001:0006`, `000C:0001` | 15/2/0, 16/2/0, 3/0/0 | `0x81` IN, 64 B |
| MI_01 | `FF42:0001` | 257/257/0 | `0x04` OUT and `0x84` IN, 256 B |
| MI_02 | `FF42:0002` | 65/0/0 | `0x83` IN, 64 B |
| MI_03 | `0001:0002` | 8/0/0 | `0x82` IN, 64 B |

The descriptors returned raw `bInterval = 4` on these endpoints. A Bragi polling-rate read reported 1000 Hz on this unit. These values describe different protocol layers.

Win32 uses a 257-byte buffer for the control interface. Byte 0 is the reserved Report ID position and contains 0. OpenLinkHub treats this byte separately from the 256-byte report. Implemented reads call `WriteFile` and then `ReadFile` on the same collection. CKSM opens it exclusively, clears its queue and reads the Bragi VID, PID, firmware and physical layout. Closing a session releases the HID handle. Reads require no mode change, keep-alive or exit command. After an I/O or framing error, CKSM closes the session because replies carry no sequence number. Each request shares a 250 ms deadline between its write and read, with 100 ms for a C7 snapshot. Windows may need additional time to cancel and drain pending I/O.

[HallJoy model research](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/docs/current/CORSAIR_K70_PRO_TKL_2026-11-07.md) · [OpenLinkHub implementation](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go) · [Microsoft HID collections](https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/top-level-collections) · [Corsair Spanish SKU](https://www.corsair.com/es/es/p/keyboards/ch-911911g-es/k70-pro-tkl-hall-effect-programmable-keyboard-es-ch-911911g-es)

## Implemented read reports

These commands use MI_01, Report ID 0 and Win32 buffer offsets. The request begins with `00 08 02 pp 00 ss` and is zero-padded to 257 bytes. `pp` is the property and `ss` is the subcommand where applicable. A successful reply begins with `00 00 02 00`. Byte 3 is the status, and the data begins at byte 4. CKSM checks length, header and status and decodes numeric fields as little-endian. The OUT report carries the query.

| Property | ss | Direction and reply data | Evidence |
| --- | --- | --- | --- |
| `11` VID | 0 | OUT → IN, u32 `1B1C` | HallJoy identity check |
| `12` PID | 0 | OUT → IN, u32 `2B14` | HallJoy identity check |
| `13` Firmware | 0 | OUT → IN, major u8, minor u8, build u16 | HallJoy and OpenLinkHub |
| `41` Physical layout | 0 | OUT → IN, u32 | HallJoy and the Web Hub `getPhysicalKeyboardLayout` getter |
| `01` Polling rate | 0 | OUT → IN, u32 code 1–7 | Bragi getter documented by PeriHub. OpenLinkHub documents all seven codes for this model. |
| `C6` Calibration | 3, 2 | OUT → IN, u16 per sensor, lower and upper bound respectively | HallJoy reads the lower bound, the upper bound and the lower bound again to detect changes. |
| `C7` Snapshot | 0 | OUT → IN, 14-bit ADC value stored as a u16 per sensor | HallJoy. CKSM only reads these reports while monitoring is active. |

### Digital key state

On the tested ISO K70 running firmware 1.12.54, a Rust probe opened `MI_02` (`FF42:0002`, USB endpoint `0x83`) with iCUE closed and only read reports. It received 16 F8/F9 notifications, covering eight presses and eight releases. Each report has 64 data bytes and begins with `00 02`. Zero-based USB byte 10 was `02` for F8 and `04` for F9, and returned to `00` on release. A Win32 reader that keeps the leading Report ID byte sees offset 11. These values match bits 65 and 66 of the OpenLinkHub Spanish ISO map, which starts at USB data byte 2. [OpenLinkHub reader](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/src/devices/k70protkl/k70protkl.go#L3435) · [Spanish ISO map](https://github.com/jurkovic-nikola/OpenLinkHub/blob/84cdcb03ffe81850bd5239014bfd126538901ea8/database/keyboard/k70protkl-es.json#L154)

Analysis of the official 1.12.54 image loaded at `0x10000` confirmed that the `C7` handler at `0x2888E` copies sensor samples. The generic getter branch at `0x288F4` returns up to four property bytes, and opcode `03` batches queries to that getter. In the USB code, `0x11BE0` sends 64-byte notifications via endpoint 3, while `0x2F6B0` sends 256-byte Bragi responses via endpoint 4. MI_02 digital state is verified. An equivalent MI_01 query remains unidentified. [Official firmware catalog](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json)

A second test read MI_01 and MI_02 together. Bit 26, mask `04` in USB byte 5, reported W as pressed between consecutive 1.9 and 2.0 mm samples. Slot 1 stored a 2.0 mm actuation point. On a slow release, the bit cleared between samples of 1.8 and 1.7 mm. These intervals reflect the monitor's resolution and sampling cadence. With W held down, two F8 presses and releases toggled only bit 65. CKSM draws the key state reported by the firmware independently of analog travel.

A later test verified Fn by itself on USB byte 17, mask `04` (bit 122 of the map). Insert, Home and Page Up were verified in USB byte 11 with masks `02`, `04` and `08`. The upper-right panel has Game Mode and Media buttons and a rotary dial. The Scroll Lock shortcut is Fn+F1. [K70 PRO TKL manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/)

After a USB power cycle the same unit reported hardware mode (`03=1`). The vendor listener saw no Fn or ordinary key events during the controlled tests. CKSM can instead use Windows Raw Input from the two MI_00 keyboard collections for ordinary keys. It matches the device and collection instance and maps scan codes to physical key positions.

The MI_00 Consumer Control collection (`000C:0001`) returned Win32 reports `02 E9 00` and `02 EA 00` when turning the dial in volume mode, and `02 CD 00` for play/pause. A report of `02 00 00` clears the action. These actions can share a report with other physical controls or shortcuts that perform the same function. The Bragi getter for property `E1` reported `0 → 1 → 0` across two presses of the Game Mode button. The GUI reads this state on MI_01 alongside travel. [USB-IF HID Usage Tables](https://usb.org/document-library/hid-usage-tables-17)

The C6 and C7 implementations support firmware 1.12.54. They require zero padding after the expected data. Calibration checks the ADC bounds of the mapped magnetic positions. Table sizes are 63 for ANSI, 64 for ISO and 67 for JIS. Each layout has two unmapped positions. HallJoy's factory curves give 41 nominal travel levels from 0 to 4 mm. The reports include simultaneous positions and use the factory key map.

## Candidate writes and open questions

The following prefixes omit the Win32 Report ID byte and the Bragi `08` header. They come from Linux code targeting MI_01. CKSM has no device write path for these commands.

| Observed command or resource | Arguments and known response | Scope |
| --- | --- | --- |
| `01 03 00 {01,02}` | SET hardware/software mode | OpenLinkHub switches modes on startup and shutdown. The mode can affect RGB and active settings. |
| `12` | Keep-alive without arguments | OpenLinkHub sends it every 20 seconds in software mode. Its necessity and effects with onboard profiles still require testing. |
| `01 01 00 rr` | SET polling rate. Codes 1→125, 2→250, 3→500, 4→1000, 5→2000, 6→4000, 7→8000 Hz | OpenLinkHub. CKSM serializes it for an offline preview. A write, persistence and re-enumeration still require capture and testing. |
| `0D 02 rr`, `06 02 …`, `05 01 02` | Open a resource, write a block and close it. Resources `32/38/33/39`, type `30 00`, count and ID/state/value triplets | OpenLinkHub uses this for primary actuation, reset and secondary actuation. Windows field semantics, readback and persistence still require testing. |
| `01 FB/FE/FF/FC 00 …` | FlashTap enablement, keys and priority | OpenLinkHub. Equivalent reads, firmware support and profile scope still require validation. |
| `01 4A 00 mm`, `01 45 00 ee` | Lock mask and enable state. Bit 0 Windows, 1 Alt+Tab, 2 Alt+F4 and 3 Shift+Tab | OpenLinkHub. Readbacks, baseline values and Game Mode scope need testing. |
| `0D 01 22`, `06 01 …`, `01 02 00 …` | Color resource, type `12 00` block, brightness | OpenLinkHub uses this sequence for host-controlled lighting. |
| `0D 02 02`, `06 02 …`, `05 01 02` | Key assignment resource with a length-prefixed data block | OpenLinkHub. Read/write format and persistence require validation. |
| Active profile selection and committing writes from CKSM | Sequence and side effects still need validation | Corsair documents 1 MB and up to five profiles. Onboard reads and an observed iCUE write are covered below. |

In the reviewed Web Hub, `getActiveHardwareProfileIndex` uses generic property `0x6E`. The profile manager reads a file index with ID `0x000F`. Both the iCUE capture and a native read confirmed the index.

A read-only test on 1.12.54 ISO with iCUE closed returned successful statuses and `0x03=2`, `0x6E=0`, `0x45=0` and `0x4A=1`. Candidate FlashTap properties returned `0xFB=0`, `0xFC=1`, `0xFE=4` and `0xFF=7`. Controlled changes are needed to associate these values with mode, profile order, lock flags and FlashTap behavior. Volatile resource `0x003A` returned 560 bytes with header `36 00 44` and 68 five-byte records. W's record was `1A 00 14 0A 0A`. The fields still need confirmation against individual Rapid Trigger changes.

## Native onboard memory reads

On firmware 1.12.54 ISO, CKSM opens each resource with `08 0D 00 rr rr` (little-endian ID), queries its size with `08 09 00`, reads successive blocks with `08 08 00` and closes the handle with `08 05 01 00`. These prefixes are for the 256-byte USB report. A valid response begins with `00 <opcode> 00`. The size is a 32-bit little-endian value at USB offset 5. Each block provides up to 253 bytes starting at offset 3. CKSM enforces per-resource size limits and a 500 ms deadline for each request.

`profiles list` follows the index to five descriptors. Each observed descriptor begins with `1E F1`. Its primary actuation reference is at offset 24. The name begins at offset 32 and its length is at offset 30. `actuation read --slot N` follows that reference and returns the `30 00` triplets. After restoring W, slot 1 returned 128 records and each of the other four returned 68. These numbers count table records, which include entries beyond the physical magnetic switches.

A Bragi SET reply typically repeats the command and returns a status code. The reviewed Linux source primarily uses this to confirm transport. Before adding a write to CKSM, verify response content and status, read the resulting setting back and check persistence after a full USB power cycle. The polling dry run prints the candidate request to stdout with or without a connected keyboard.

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

The immediate read matched all 387 proposed bytes. Windows then observed the keyboard absent for 7.21 seconds during a physical USB disconnect and reconnect. A fresh read matched the proposed bytes again. This establishes that writing the existing primary resource and closing its handle was sufficient in this trial. The probe sent no delete, descriptor write, index write, or separate commit request. The public CKSM build remains read-only.

The probe restored the original bytes with the same sequence. The immediate read matched the original backup. Windows measured 10.50 seconds of device absence during a second USB cycle, after which both the probe and CKSM's backup verifier confirmed an exact match with the original 387 bytes.

| Primary table state | SHA-256 |
| --- | --- |
| Baseline, W at 2.0 mm | `2fc47d84ecf6f3d88cecec45779e447bc7a7356f03db353441e260c5c807ef07` |
| Native trial, W at 1.9 mm | `fcacbf8996a3731f05b4918d070d1ed96a0dd7a6c98416d2f849b49ce84ce478` |

## OpenLinkHub issue #326

A report describes repeated reboots on an ABS unit, including with the original cable and at 1000 Hz. Another PBT unit with the same PID and no prior iCUE setup did not reproduce the behavior. The author reported that a reset cleared the issue. The cable, endpoint changes, prior configuration and the stored profile were discussed as hypotheses. The report did not isolate a specific packet. [OpenLinkHub #326](https://github.com/jurkovic-nikola/OpenLinkHub/issues/326)

CKSM uses its own startup sequence. A factory reset deletes onboard profiles and must be performed manually. [Corsair manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/)

[PeriHub Bragi documentation](https://github.com/hex-dump/perihub/blob/d0f51b13e5bb5a7c004ce6508284c48a660f5ca9/docs/protocols/corsair-bragi.md) · [ckb-next #1119](https://github.com/ckb-next/ckb-next/issues/1119) · [OpenRGB #5084](https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/5084) · [Official firmware catalog](https://www.corsair.com/firmware-storage/firmware/public/fw/k70-pro-rgb-tkl_1b1c_2b14.json) · [Corsair Web Hub](https://www.corsair.com/web-hub/) (reviewed bundle SHA-256 `3ac5e45206ec55cd677c21f938ea5524446a1e4554f91bdabe8b94dae6999b27`)
