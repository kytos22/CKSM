# Compatibility matrix

English | [Español](docs/es/COMPATIBILITY.md)

This release discovers and supports the wired `1B1C:2B14` model on Windows 11 x64. This matrix identifies where the evidence comes from. HallJoy results refer to HallJoy's own application.

| Feature | Status and scope |
| --- | --- |
| USB VID/PID and HID collection discovery | Hardware-verified. Windows detected `1B1C:2B14` and MI_01 `FF42:0001`. |
| Bragi identity and firmware version | Hardware-verified with CKSM. Device `1B1C:2B14`, firmware 1.12.54, ISO layout. |
| ANSI, ISO, JIS and ABS/PBT variants | HallJoy and available reports show the same PID. CKSM assumes compatibility for the tested interface and firmware. Property `0x41` identifies layout. The PID does not identify the keycaps or their legends. |
| Spanish ISO | Geometry, legends and multi-key selection are implemented in the GUI. |
| Analog travel on 1.12.54 | Hardware-verified. C6/C7 returned 62 resting ISO positions. The CLI tracked W and A motion, simultaneous travel and release. ANSI and JIS still need hardware testing. |
| Digital key state on 1.12.54 ISO | F8, F9, W, Fn, Insert, Home and Page Up were hardware-verified on MI_02. W and F8 report independently when pressed together. The diagram includes the top Game, Media and Dial controls. Their actions require separate testing. |
| Layout code 3 and other firmware versions for C6/C7 | Unsupported in this release. |
| Read polling rate | Hardware-verified with CKSM. The device reported 1000 Hz. |
| Set polling rate up to 8000 Hz | Linux source documents the report. Available as an offline preview. Writes still need hardware testing. |
| Read primary actuation | All five slots return a per-key table on 1.12.54 ISO. W was verified at 1.9 and 2.0 mm. |
| Set actuation globally, individually or for selected keys | iCUE saved the setting to the first slot. CKSM writes still need verification. |
| Rapid Trigger, press/release sensitivity, reset and Dual Actuation | Reverse engineering and firmware limit checks are pending. |
| FlashTap/SOCD | Candidate reports in the Linux source. Reads, writes and behavior still require validation. |
| Game Mode and Windows key lock | Candidate reports in the Linux source. Firmware and per-profile behavior still require validation. |
| Per-key RGB, static colors, brightness and software effects | Color and brightness writes are documented on Linux. Windows support is pending. |
| Hardware RGB effects, speed, direction and preview | The configuration and effect lifecycle still need reverse engineering. |
| Key assignments | Candidate write on Linux. Reads and application are pending. |
| Local JSON export, import and partial identity/polling backup | Implemented and covered by automated tests. |
| List onboard slots | Both the GUI and CLI read the index and slot names on 1.12.54 ISO. |
| Actuation persistence | iCUE saved a change to slot 1. Rust read it after a USB disconnect and reconnect with iCUE closed. Direct readback also verified the return to 2.0 mm. |
| Active profile, full backup, restore and writes from CKSM | Implementation and validation are pending. |
| Other keyboards, virtual controllers and receivers | Unsupported. |

Corsair lists 61 magnetic keys on ANSI, 62 on ISO and 65 on JIS. The remaining 23 mechanical keys provide digital input only. Corsair specifies an actuation range of 0.1 to 4.0 mm in 0.1 mm steps on updated firmware, with a recommended range of 0.3 to 3.6 mm. Game Mode settings can override profile settings, and the manual describes differences between revisions. [Corsair manual](https://www.corsair.com/uk/en/explorer/gamer/keyboards/k70-pro-tkl/) · [HallJoy ISO test](https://github.com/PashOK7/HallJoy/blob/df985ae7f7c242d5846643b4eae65a4c5544ae2d/docs/current/CORSAIR_K70_PRO_TKL_2026-11-07.md)

## Hardware tests

On November 29, 2026, the ISO unit responded to 20 consecutive travel queries at 10 Hz with 62 calibrated positions and zero travel on the first resting sample. An extended resting test recorded 1,094 samples over 55 seconds. The CLI reopened the HID handle after the monitor closed.

In a 60-second movement test at 20 Hz, the CLI received 1,193 valid samples. W reached 4.0 mm, with 61 consecutive samples of partial travel. A reached 3.8 mm. W and A were both active in 46 samples and both returned to 0.0 mm. A simulated transport test covered disconnecting while the monitor was running.

On November 30, the CLI verified six HID collections, firmware 1.12.54 ISO, a configured polling rate of 1000 Hz, all five slot names and W at 2.0 mm in each slot. Exporting and loading a local diagnostic snapshot returned the same validated JSON. An experimental probe read FlashTap and key lock properties and a candidate Rapid Trigger resource. Hardware tests that correlate those values with changes in behavior are still pending.

1. Run `diagnose`. Check that there is one candidate control collection and that normal typing works.
2. Run `diagnose --probe`. Record firmware, layout and polling rate with iCUE closed.
3. Run `monitor-analog --seconds 15`. Try a slow press, holding at partial travel, two keys together and release. Use the GUI monitor to check digital presses on a mechanical key as well.
4. Unplug the keyboard while the monitor runs. Samples should disappear and the handle should close. Reconnect, confirm enumeration and restart the monitor manually.
5. Once a write method is verified, check immediate readback, closing the application, disconnecting, fully powering off and reading on a second PC. Record the value and active profile at each step.

Confirm the resulting setting with a readback after any write. [Capture procedure](CAPTURES.md)
