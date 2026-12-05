#![forbid(unsafe_code)]

mod capture;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use corsair_devices::{APP_VERSION, Device, MODEL, iso_actuation_key_id};
use corsair_profiles::{ActuationBackup, DeviceSnapshot, Layout, WorkspaceProfile};
use corsair_protocol::{Read, polling_write_preview};
use std::{
    io::{self, Write},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "spm-cli",
    version = APP_VERSION,
    about = "SPM · Standalone Peripheral Manager (initial support for K70 PRO TKL 1B1C:2B14)"
)]
struct Cli {
    /// Write debug diagnostics to stderr.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List HID collections without sending commands to the keyboard.
    List,
    /// Read the Bragi identity, firmware and physical layout.
    Info,
    /// List the collections and report sizes that Windows reports.
    Interfaces,
    /// Inspect HID collections and detect applications that may interfere.
    Diagnose {
        /// Also read the keyboard identity and polling rate.
        #[arg(long)]
        probe: bool,
    },
    /// List onboard profiles and manage local snapshots.
    Profiles {
        #[command(subcommand)]
        command: ProfileCommand,
    },
    /// Read primary actuation stored in onboard memory.
    Actuation {
        #[command(subcommand)]
        command: ActuationCommand,
    },
    /// Read live or onboard Rapid Trigger settings.
    RapidTrigger {
        #[command(subcommand)]
        command: RapidTriggerCommand,
    },
    /// Read the configured polling rate.
    PollingRate {
        #[command(subcommand)]
        command: ReadOnly,
    },
    /// Stream per-key travel samples as JSON Lines for a limited session.
    MonitorAnalog {
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=3600))]
        seconds: u64,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u64).range(1..=30))]
        hz: u64,
        /// Include all magnetic keys. The default reports changes and releases.
        #[arg(long)]
        all: bool,
    },
    /// Preview Bragi reports offline without opening a device.
    DryRun {
        #[command(subcommand)]
        command: Preview,
    },
    /// Compare Wireshark or TShark TSV exports.
    Capture {
        #[command(subcommand)]
        command: CaptureCommand,
    },
}

#[derive(Subcommand)]
enum ReadOnly {
    Read,
}

#[derive(Subcommand)]
enum RapidTriggerCommand {
    Read {
        /// Read the settings saved in this profile rather than the live table.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: Option<u8>,
    },
}

#[derive(Subcommand)]
enum ActuationCommand {
    /// Return the slot table as JSON.
    Read {
        /// Onboard memory slot number.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
    /// Read saved secondary actuation and reset thresholds as JSON.
    Advanced {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
    /// Save a slot's primary actuation table to a new local JSON file.
    Backup {
        path: PathBuf,
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
    /// Compare a local actuation backup with the slot currently on the keyboard.
    Verify { path: PathBuf },
    /// Preview a single-key change from a local backup without opening the keyboard.
    Preview {
        path: PathBuf,
        /// A key such as W, 0, Space or a physical HID usage such as 0xE1.
        #[arg(long)]
        key: String,
        /// The proposed point in tenths of a millimeter, such as 19 for 1.9 mm.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=40))]
        tenths_mm: u8,
    },
}

#[derive(Subcommand)]
enum ProfileCommand {
    /// Read the index and names of the onboard memory slots.
    List,
    /// Read saved indicator colors, dial modes, shortcut mask and FlashTap for one slot.
    Settings {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
    /// Read saved RGB effect layers for one onboard slot.
    Lighting {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
    /// Read custom assignments saved in one onboard slot.
    Assignments {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
    /// Save the keyboard identity and available polling rate as JSON.
    Backup { path: PathBuf },
    /// Validate and display a local profile without applying it to the keyboard.
    Restore { path: PathBuf },
}

#[derive(Subcommand)]
enum Preview {
    /// Preview identity queries.
    Info,
    /// Preview the polling rate write documented on Linux for research.
    PollingRate { hz: u16 },
}

#[derive(Subcommand)]
enum CaptureCommand {
    /// Compare reports in order across two single-direction exports.
    Compare {
        before: PathBuf,
        after: PathBuf,
        /// Only compare reports from this USB endpoint, such as 0x81.
        #[arg(long)]
        endpoint: Option<String>,
    },
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, value)?;
    writeln!(out)?;
    Ok(())
}

fn print_report(name: &str, report: &[u8]) {
    println!("{name} ({} bytes)", report.len());
    for (line, chunk) in report.chunks(16).enumerate() {
        let hex: Vec<_> = chunk.iter().map(|byte| format!("{byte:02x}")).collect();
        println!("{:03x}  {}", line * 16, hex.join(" "));
    }
}

fn actuation_key_id(key: &str) -> Option<u8> {
    let key = key.trim().to_ascii_lowercase();
    let usage = match key.as_bytes() {
        [letter @ b'a'..=b'z'] => u16::from(letter - b'a' + 0x04),
        [digit @ b'1'..=b'9'] => u16::from(digit - b'1' + 0x1e),
        [b'0'] => 0x27,
        b"space" => 0x2c,
        b"enter" => 0x28,
        b"fn" => 0x409,
        _ => u16::from_str_radix(key.strip_prefix("0x")?, 16).ok()?,
    };
    iso_actuation_key_id(usage)
}

fn actuation(command: ActuationCommand) -> Result<()> {
    match command {
        ActuationCommand::Read { slot } => {
            print_json(&registered_keyboard()?.actuation_table(slot)?)
        }
        ActuationCommand::Advanced { slot } => {
            print_json(&registered_keyboard()?.advanced_actuation(slot)?)
        }
        ActuationCommand::Backup { path, slot } => {
            let mut device = registered_keyboard()?;
            let table = device.actuation_table(slot)?;
            let backup = ActuationBackup::new(device.identity().clone(), table)?;
            backup.export(&path)?;
            println!(
                "Slot {slot} primary actuation backed up to {}",
                path.display()
            );
            Ok(())
        }
        ActuationCommand::Verify { path } => {
            let backup = ActuationBackup::load(&path)?;
            let slot = backup.table().profile.slot;
            let mut device = registered_keyboard()?;
            let table = device.actuation_table(slot)?;
            let exact = backup.verify(device.identity(), &table)?;
            println!("Slot {slot} matches the backup");
            if exact {
                println!("The primary table matches byte for byte.");
            } else {
                println!("The device returned the records in a different order.");
            }
            Ok(())
        }
        ActuationCommand::Preview {
            path,
            key,
            tenths_mm,
        } => {
            let backup = ActuationBackup::load(&path)?;
            let key_id = actuation_key_id(&key).with_context(|| {
                format!("{key:?} is not a recognized magnetic key on the Spanish ISO layout")
            })?;
            let proposed = backup.preview(key_id, tenths_mm)?;
            let before = backup
                .table()
                .entries
                .iter()
                .find(|entry| entry.key_id == key_id)
                .context("The key is missing from the actuation backup")?;
            let current = f32::from(before.tenths_mm) / 10.0;
            let after = f32::from(tenths_mm) / 10.0;
            println!(
                "Slot {} · {} · {current:.1} → {after:.1} mm",
                proposed.profile.slot,
                key.trim().to_uppercase()
            );
            println!(
                "Other records unchanged: {}. Offline preview.",
                proposed.entries.len() - 1
            );
            Ok(())
        }
    }
}

fn monitor(seconds: u64, hz: u64, all: bool) -> Result<()> {
    let mut analog = registered_keyboard()?.analog()?;
    let until = Instant::now() + Duration::from_secs(seconds);
    let tick = Duration::from_nanos(1_000_000_000 / hz);
    let mut previous = std::collections::BTreeMap::new();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    while Instant::now() < until {
        let start = Instant::now();
        let mut items = analog.sample()?;
        if !all {
            items.retain(|key| {
                let depth = key.tenths_mm;
                previous.insert(key.usage, depth).unwrap_or(0) != depth
            });
        }
        if !items.is_empty() {
            serde_json::to_writer(&mut stdout, &items)?;
            writeln!(stdout)?;
            stdout.flush()?;
        }
        thread::sleep(
            tick.saturating_sub(start.elapsed())
                .min(until.saturating_duration_since(Instant::now())),
        );
    }
    Ok(())
}

fn registered_keyboard() -> Result<Device> {
    let key = corsair_profiles::keyboard_registration::load()?
        .context("Pair the keyboard in SPM before accessing it from the CLI")?;
    Ok(Device::connect_for(&key)?)
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::List => {
            let rows = corsair_hid::enumerate(corsair_devices::VID, corsair_devices::PID)?;
            if rows.is_empty() {
                println!("{MODEL} not found");
            } else {
                println!("{MODEL} 1B1C:2B14 · {} HID collections", rows.len());
            }
        }
        Command::Interfaces => print_json(&corsair_devices::interfaces()?)?,
        Command::Info => print_json(registered_keyboard()?.identity())?,
        Command::Diagnose { probe } => {
            let interfaces = corsair_devices::interfaces()?;
            let conflicts = corsair_hid::conflicting_processes()?;
            print_json(&serde_json::json!({
                "model": MODEL, "interfaces": interfaces, "possible_conflicts": conflicts,
                "mode": if probe { "read_only" } else { "passive" }
            }))?;
            if probe {
                let mut device = registered_keyboard()?;
                print_json(device.identity())?;
                println!("Configured polling rate: {} Hz", device.polling_rate()?);
            }
        }
        Command::PollingRate { .. } => println!("{} Hz", registered_keyboard()?.polling_rate()?),
        Command::Actuation { command } => actuation(command)?,
        Command::RapidTrigger {
            command: RapidTriggerCommand::Read { slot },
        } => {
            use corsair_devices::RapidTriggerSource;
            let source = slot.map_or(RapidTriggerSource::Live, RapidTriggerSource::Profile);
            print_json(&registered_keyboard()?.rapid_trigger_table(source)?)?;
        }
        Command::Profiles { command } => match command {
            ProfileCommand::List => print_json(&registered_keyboard()?.profile_slots()?)?,
            ProfileCommand::Settings { slot } => {
                print_json(&registered_keyboard()?.stored_profile_settings(slot)?)?;
            }
            ProfileCommand::Lighting { slot } => {
                print_json(&registered_keyboard()?.stored_lighting(slot)?)?;
            }
            ProfileCommand::Assignments { slot } => {
                print_json(&registered_keyboard()?.stored_assignments(slot)?)?;
            }
            ProfileCommand::Backup { path } => {
                let mut device = registered_keyboard()?;
                let identity = device.identity().clone();
                let layout = match identity.region {
                    corsair_devices::Region::Ansi => Layout::Ansi,
                    corsair_devices::Region::Jis => Layout::Jis,
                    _ => Layout::IsoEs,
                };
                let polling_hz = match device.polling_rate() {
                    Ok(hz) => Some(hz),
                    Err(error) => {
                        eprintln!("Polling rate omitted: {error}");
                        None
                    }
                };
                let mut profile = WorkspaceProfile::default();
                profile.name = "Diagnostic snapshot".into();
                profile.layout = layout;
                profile.device_snapshot = Some(DeviceSnapshot {
                    identity,
                    polling_hz,
                });
                corsair_profiles::export(&path, &profile)
                    .with_context(|| format!("saving {}", path.display()))?;
                println!("Partial snapshot saved to {}", path.display());
            }
            ProfileCommand::Restore { path } => print_json(&corsair_profiles::load(&path)?)?,
        },
        Command::MonitorAnalog { seconds, hz, all } => monitor(seconds, hz, all)?,
        Command::DryRun { command } => match command {
            Preview::Info => {
                for command in [Read::Vendor, Read::Product, Read::Firmware, Read::Region] {
                    print_report(&format!("{command:?}"), &command.report());
                }
            }
            Preview::PollingRate { hz } => print_report(
                "SET_POLLING_RATE · offline candidate (OpenLinkHub)",
                &polling_write_preview(hz)?,
            ),
        },
        Command::Capture {
            command:
                CaptureCommand::Compare {
                    before,
                    after,
                    endpoint,
                },
        } => {
            print_json(&capture::compare(&before, &after, endpoint.as_deref())?)?;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    corsair_hid::init_selective_discovery();
    if cli.verbose {
        tracing_subscriber::fmt()
            .with_max_level(tracing_subscriber::filter::LevelFilter::DEBUG)
            .with_writer(io::stderr)
            .init();
    }
    run(cli.command)
}
