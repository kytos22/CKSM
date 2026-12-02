# CKSM — Corsair Keyboard Standalone Manager

English | [Español](docs/es/README.md)

CKSM is a portable Rust desktop application and CLI for Corsair keyboards on Windows 11 x64. Initial support is for the wired **Corsair K70 PRO TKL Hall Effect** (`1B1C:2B14`). Onboard memory and key press reads have been verified on the ISO variant running firmware `1.12.54`.

CKSM reads the keyboard identity, firmware, physical layout, polling rate, magnetic travel and primary actuation stored in each slot. Editing and saving settings to the keyboard are still in development. [Compatibility matrix](COMPATIBILITY.md) · [USB protocol](PROTOCOL.md)

## Run CKSM

Extract the portable package to a writable folder and open **cksm.exe**. Connect the keyboard by USB. Close iCUE, SignalRGB, OpenRGB or HallJoy if they are using the HID control collection. CKSM uses the Windows HID driver. [Download the latest release](https://github.com/kytos22/CKSM/releases/latest)

Use the **English / Español** menu in the top-right corner to change the interface language. CKSM saves the choice to `cksm-language.txt` next to the executable. The language setting and the physical keyboard layout are independent. The CLI help is in English. [Spanish CLI examples and guides](docs/es/README.md)

- **Read from Device** reads the firmware, physical layout and polling rate. USB detection starts automatically.
- **Start monitor** shows magnetic travel as a bar and lights up the key in amber on a press. On ISO firmware 1.12.54, CKSM uses Windows Raw Input from the K70 when firmware key reports are unavailable. The Windows source shows keys the keyboard sends to the operating system. Fn on its own requires firmware reports. Hold Ctrl or Shift to select multiple keys. Reads continue until you stop the monitor or close the window.
- **Game** stays green while Game Mode is on. Its border flashes amber when the keyboard reports the mode switching on or off. **Media** flashes on play/pause, and **Dial** flashes on volume changes or mute.
- **Profiles → Read slots** shows the five slots and their names. In **Actuation**, select a slot and choose **Read actuation** to see stored distances by physical key name. Select keys in the diagram to narrow the results. Unmapped records are under **Unmapped firmware records**. Stop the monitor before reading onboard memory.
- In **Stored actuation**, enter a new JSON path and choose **Export backup**. Relative paths start in the folder that contains `cksm.exe`. Use **Open backup** to inspect a copy without the keyboard, or **Verify with keyboard** to compare the displayed copy with a fresh read of its slot. Click one enabled magnetic key in the Spanish ISO diagram and use the slider to preview its new distance. The preview runs in memory and shows how many records stay the same.
- **Export Profile** saves the layout, key selection and an optional diagnostic snapshot in a new JSON file. **Restore Backup** loads that JSON into the local session. The device write buttons are currently disabled.

From PowerShell in the folder containing the executables:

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
.\cksm-cli.exe actuation backup .\slot-1-actuation.json --slot 1
.\cksm-cli.exe actuation verify .\slot-1-actuation.json
.\cksm-cli.exe actuation preview .\slot-1-actuation.json --key W --tenths-mm 19
.\cksm-cli.exe profiles backup .\k70-diagnostics.json
.\cksm-cli.exe profiles restore .\k70-diagnostics.json
.\cksm-cli.exe dry-run polling-rate 8000
```

`actuation read` defaults to the first slot. In its JSON output, `tenths_mm` is measured in tenths of a millimeter and W is `key_id: 26` (`0x1A`). The output includes the complete table and any extra entries stored by the firmware. `rapid-trigger read` reports that the feature is still under investigation. `monitor-analog` reports changes and releases. Use `--all` to include every position in every sample.

The actuation backup stores the slot identity, the primary table and all its records in order. Verification compares a fresh read of that slot with the backup and reports when only the record order differs. The preview opens the local JSON and proposes one new value. The keyboard and backup file are read-only during a preview.

## Build

Use Windows 11 x64, Rust 1.100.1 and the x64 C++ tools from Visual Studio Build Tools with the Windows SDK. Cargo accesses the registry on the first build. The binaries use a static C runtime and the system HID driver. `Cargo.lock` pins workspace dependencies.

Each run of `Build.ps1` produces a version with the base from `Cargo.toml`, a UTC timestamp and a unique suffix. It appears in the window title, in `cksm-cli.exe --version` and in `VERSION.txt` inside the portable ZIP. Direct Cargo builds use `+dev`.

```powershell
pwsh -File .\scripts\Test.ps1
pwsh -File .\scripts\Build.ps1
pwsh -File .\scripts\Run.ps1
pwsh -File .\scripts\Run.ps1 -Cli diagnose --probe
```

The scripts use the following Cargo commands:

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace --target x86_64-pc-windows-msvc
```

CKSM uses eframe 0.37 with Glow, hidapi 2.6.7 with its native Windows backend for discovery and notifications, and windows-sys for timed Win32 I/O. Normal operation requires neither iCUE, Internet access, administrator permissions nor a background service. Connection detection polls HID metadata every three seconds, and the worker requests a redraw when device state changes. The active monitor queries travel at up to a nominal 30 Hz and reads the latest reported key state. Capture analysis runs offline in the CLI.

| Crate | Responsibility |
| --- | --- |
| corsair-hid | HID discovery, collection identification, Win32 I/O and timeouts |
| corsair-protocol | Bragi reports, response validation and sessions |
| corsair-devices | K70 identity, firmware, layout maps, travel and onboard reads |
| corsair-profiles | Versioned local JSON, validation and export without overwriting existing files |
| corsair-cli | Diagnostics, monitor, dry runs and capture comparison |
| corsair-gui | Native interface, interactive keyboard and HID worker |

GitHub Actions tests and packages the Windows build. A tag beginning with `v` publishes the portable ZIP and source archive.

[Device Memory Mode capture guide](CAPTURES.md) · [Third-party licenses](THIRD_PARTY_LICENSES.md)
