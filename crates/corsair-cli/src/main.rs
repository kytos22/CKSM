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
    about = "CKSM · Corsair Keyboard Standalone Manager (soporte inicial K70 PRO TKL 1B1C:2B14)"
)]
struct Cli {
    /// Escribe diagnóstico técnico en stderr.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lista colecciones del modelo, sin enviar comandos al teclado.
    List,
    /// Lee la identidad Bragi, el firmware y la región física.
    Info,
    /// Lista las colecciones y los tamaños de informes declarados por Windows.
    Interfaces,
    /// Inspección HID pasiva y detección de aplicaciones en conflicto.
    Diagnose {
        /// Añade una lectura de identidad y polling en el teclado.
        #[arg(long)]
        probe: bool,
    },
    /// Operaciones de perfiles y copias locales.
    Profiles {
        #[command(subcommand)]
        command: ProfileCommand,
    },
    /// Lee la actuación primaria guardada en memoria interna.
    Actuation {
        #[command(subcommand)]
        command: ActuationCommand,
    },
    /// Estado de la lectura de Rapid Trigger.
    RapidTrigger {
        #[command(subcommand)]
        command: ReadOnly,
    },
    /// Lee la frecuencia de sondeo configurada.
    PollingRate {
        #[command(subcommand)]
        command: ReadOnly,
    },
    /// Emite muestras de recorrido por tecla como JSON Lines durante una sesión limitada.
    MonitorAnalog {
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=3600))]
        seconds: u64,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u64).range(1..=30))]
        hz: u64,
        /// Incluye todas las teclas magnéticas. Por defecto solo muestra cambios y liberaciones.
        #[arg(long)]
        all: bool,
    },
    /// Muestra informes Bragi offline, sin abrir ningún dispositivo.
    DryRun {
        #[command(subcommand)]
        command: Preview,
    },
    /// Compara exportaciones TSV de Wireshark/TShark.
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
    /// Devuelve la tabla de la ranura en JSON.
    Read {
        /// Número de ranura de memoria interna.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
        slot: u8,
    },
}

#[derive(Subcommand)]
enum ProfileCommand {
    /// Lee el índice y los nombres de las ranuras de memoria interna.
    List,
    /// Guarda en JSON la identidad y el polling leídos, si están disponibles.
    Backup { path: PathBuf },
    /// Valida y muestra un perfil local, sin aplicar datos al teclado.
    Restore { path: PathBuf },
}

#[derive(Subcommand)]
enum Preview {
    /// Consulta de identidad.
    Info,
    /// Escritura de polling documentada en Linux. Vista de investigación solamente.
    PollingRate { hz: u16 },
}

#[derive(Subcommand)]
enum CaptureCommand {
    /// Compara informes en dos exportaciones de una sola dirección, por orden.
    Compare {
        before: PathBuf,
        after: PathBuf,
        /// Ignora filas fuera de este endpoint USB. Ejemplo: 0x81.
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
                println!("{MODEL} ausente");
            } else {
                println!("{MODEL} 1B1C:2B14 · {} colecciones HID", rows.len());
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
                println!("Polling configurado: {} Hz", device.polling_rate()?);
            }
        }
        Command::PollingRate { .. } => println!("{} Hz", Device::connect()?.polling_rate()?),
        Command::Actuation {
            command: ActuationCommand::Read { slot },
        } => print_json(&Device::connect()?.actuation_table(slot)?)?,
        Command::RapidTrigger { .. } => {
            bail!("lectura de Rapid Trigger pendiente de ingeniería inversa")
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
                        eprintln!("Polling omitido: {error}");
                        None
                    }
                };
                let mut profile = WorkspaceProfile::default();
                profile.name = "Instantánea de diagnóstico".into();
                profile.layout = layout;
                profile.device_snapshot = Some(DeviceSnapshot {
                    identity,
                    polling_hz,
                });
                corsair_profiles::export(&path, &profile)
                    .with_context(|| format!("guardando {}", path.display()))?;
                println!("Instantánea parcial guardada en {}", path.display());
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
                "SET_POLLING_RATE · candidato offline (OpenLinkHub)",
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
