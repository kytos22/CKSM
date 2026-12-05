# SPM — Standalone Peripheral Manager

English | [Español](docs/es/README.md)

SPM is a portable Rust app for Windows 11 x64. Register your peripherals once, switch between them from the device selector and review changes before applying them. Registered devices stay visible when disconnected. A companion Stream Deck plugin displays battery levels and other readings while SPM runs.

| Device | What you can do in SPM |
| --- | --- |
| Corsair K70 PRO TKL Hall Effect | Monitor key travel, edit actuation and Rapid Trigger, configure RGB, profiles and polling rate. |
| Logitech G PRO X SUPERLIGHT 2 | Check battery and connection, adjust DPI and report rate, edit onboard buttons and profiles. |
| ASTRO A50 (Gen 5) | Check battery and game/voice balance, adjust volume, microphone, EQ and StreamPort. |

**Preview.** Support varies by firmware and connection. Physical testing covers the ISO K70 on firmware 1.12.54, mouse readings over LIGHTSPEED and headset readings through the A50 base. Direct USB on the mouse and several write operations still need hardware validation. Consult the [compatibility matrix](COMPATIBILITY.md) before editing onboard settings. If a multi-setting Game Mode update is interrupted, reconnect and check each value before retrying.

[User guide and CLI](GUIDE.md) · [USB protocol](PROTOCOL.md)

## Run SPM

1. Open [Releases](https://github.com/kytos22/SPM/releases), select an **SPM** release and download `spm-windows-x64.zip`. Extract it to a writable folder and run `spm.exe`.
2. Connect the keyboard, mouse receiver or A50 base. If another app holds the device, close it before scanning.
3. Open **Devices → Add device**, scan and register your unit. Select its card to see settings. Press **Ctrl+K** to find a control.

Use the **English / Español** menu in the top-right corner to change the interface language. SPM saves the choice to `spm-language.txt` next to the executable. The language setting and the physical keyboard layout are independent. The CLI help is in English. [Spanish CLI examples and guides](docs/es/GUIDE.md)

Use **Theme** to select **Automatic**, **Light**, or **Dark** and choose an accent color. Automatic follows the Windows app theme. SPM remembers both preferences, and the default accent is blue.

If you are upgrading from CKSM, SPM can read your saved keyboard pairing. Keep `cksm-language.txt` beside the new executable to reuse the existing language preference there.

### Stream Deck

Install the companion `com.spm.peripherals.streamDeckPlugin` on Windows with Stream Deck 7.1 or later. Open the matching SPM build and add **SPM Peripherals → Device status** to a key. Choose the device and metric in the key settings.

| Device | Available key metrics |
| --- | --- |
| ASTRO A50 (Gen 5) | Battery, dock / charge status, connection, hardware volume, game / voice mix |
| PRO X SUPERLIGHT 2 family | Battery, battery status, connection, X and Y sensitivity, report rate, onboard profile |
| Corsair K70 PRO TKL | Connection, active onboard slot, effective report rate, Game Mode, backlight brightness |

Battery keys show a battery icon with proportional fill and an exact percentage. The fill changes from blue to amber at 20% and red at 10%. A green fill and lightning symbol indicate charging or a docked headset. Headset volume and keyboard brightness use a bar with their current value.

SPM refreshes the readings roughly every 15 seconds while at least one key is visible. Press a key to request a refresh. The plugin reads through the running SPM application. The local exchange contains display values and omits hardware serial numbers.

## Build

Use Windows 11 x64, Rust 1.100.1 and the x64 C++ tools from Visual Studio Build Tools with the Windows SDK. Cargo accesses the registry on the first build. The binaries use a static C runtime and the system HID driver. `Cargo.lock` pins workspace dependencies.

Each run of `Build.ps1` produces a version with the base from `Cargo.toml`, a UTC timestamp and a unique suffix. It appears in the window title, in `spm-cli.exe --version` and in `VERSION.txt` inside the portable ZIP. Direct Cargo builds use `+dev`.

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

SPM uses eframe 0.37 with Glow, hidapi 2.6.7 with its native Windows backend for discovery and notifications, and windows-sys for timed Win32 I/O. Normal operation requires neither iCUE, Internet access, administrator permissions nor a background service. Connection detection polls HID metadata every three seconds, and the worker requests a redraw when device state changes. The active monitor queries travel at up to a nominal 30 Hz and reads the latest reported key state. Capture analysis runs offline in the CLI.

| Crate | Responsibility |
| --- | --- |
| corsair-hid | HID discovery, collection identification, Win32 I/O and timeouts |
| corsair-protocol | Bragi reports, response validation and sessions |
| corsair-devices | K70 identity, firmware, layout maps, travel and onboard reads |
| corsair-profiles | Versioned local JSON, validation and export without overwriting existing files |
| corsair-cli | Diagnostics, monitor, dry runs and capture comparison |
| corsair-gui | Native interface, interactive keyboard and HID worker |

GitHub Actions checks the Rust workspace and the Stream Deck plugin. Version tags publish the portable app, plugin and source archive.

[Device Memory Mode capture guide](CAPTURES.md) · [Third-party licenses](THIRD_PARTY_LICENSES.md)
