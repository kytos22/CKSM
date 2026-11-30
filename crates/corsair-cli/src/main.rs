#![forbid(unsafe_code)]

mod capture;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use corsair_devices::{APP_VERSION, Device, MODEL};
use corsair_profiles::{DeviceSnapshot, Layout, WorkspaceProfile};
use corsair_protocol::{Read, polling_write_preview};
use std::{
    io::{self, Write},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "cksm-cli",
    version = APP_VERSION,
    about = "CKSM · Corsair Keyboard Standalone Manager (initial support for K70 PRO TKL 1B1C:2B14)"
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
    /// Show the status of Rapid Trigger read support.
    RapidTrigger {
        #[command(subcommand)]
        command: ReadOnly,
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
enum ActuationCommand {
    /// Return the slot table as JSON.
    Read {
        /// Onboard memory slot number.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
}

#[derive(Subcommand)]
enum ProfileCommand {
    /// Read the index and names of the onboard memory slots.
    List,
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

fn monitor(seconds: u64, hz: u64, all: bool) -> Result<()> {
    let mut analog = Device::connect()?.analog()?;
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
        Command::Info => print_json(Device::connect()?.identity())?,
        Command::Diagnose { probe } => {
            let interfaces = corsair_devices::interfaces()?;
            let conflicts = corsair_hid::conflicting_processes()?;
            print_json(&serde_json::json!({
                "model": MODEL, "interfaces": interfaces, "possible_conflicts": conflicts,
                "mode": if probe { "read_only" } else { "passive" }
            }))?;
            if probe {
                let mut device = Device::connect()?;
                print_json(device.identity())?;
                println!("Configured polling rate: {} Hz", device.polling_rate()?);
            }
        }
        Command::PollingRate { .. } => println!("{} Hz", Device::connect()?.polling_rate()?),
        Command::Actuation {
            command: ActuationCommand::Read { slot },
        } => print_json(&Device::connect()?.actuation_table(slot)?)?,
        Command::RapidTrigger { .. } => {
            bail!("Reading Rapid Trigger settings is still under investigation")
        }
        Command::Profiles { command } => match command {
            ProfileCommand::List => print_json(&Device::connect()?.profile_slots()?)?,
            ProfileCommand::Backup { path } => {
                let mut device = Device::connect()?;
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
