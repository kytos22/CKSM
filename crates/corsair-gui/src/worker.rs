use corsair_devices::{
    ActuationTable, Device, DigitalKeys, Identity, InterfaceReport, KeyTravel, ProfileSlot,
};
use corsair_profiles::{ActuationBackup, DeviceSnapshot};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub enum Command {
    Scan,
    Read,
    ProfileSlots,
    ActuationTable(u8),
    OpenActuationBackup(PathBuf),
    ExportActuationBackup(PathBuf, ActuationBackup),
    VerifyActuation(ActuationBackup),
    Start,
    Stop,
    Exit,
}

pub enum Event {
    Usb(Result<Vec<InterfaceReport>, String>),
    Snapshot(Result<DeviceSnapshot, String>),
    ProfileSlots(Result<Vec<ProfileSlot>, String>),
    ActuationTable(Result<ActuationBackup, String>),
    ActuationBackupOpened(Result<ActuationBackup, String>),
    ActuationBackupExported(Result<(), String>),
    ActuationVerified(Result<bool, String>),
    Notice(String),
    Monitoring(bool),
    Samples(Vec<KeyTravel>),
    Pressed(Vec<u16>),
}

pub struct Worker {
    pub events: Receiver<Event>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (commands, requests) = mpsc::channel();
        let (responses, events) = mpsc::channel();
        let thread = thread::spawn(move || run(&ctx, &requests, &responses));
        Self {
            events,
            commands,
            thread: Some(thread),
        }
    }

    pub fn send(&self, command: Command) -> bool {
        self.commands.send(command).is_ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.send(Command::Exit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read_actuation(slot: u8) -> Result<(Identity, ActuationTable), String> {
    let mut device = Device::connect().map_err(|error| error.to_string())?;
    let table = device
        .actuation_table(slot)
        .map_err(|error| error.to_string())?;
    Ok((device.identity().clone(), table))
}

fn actuation_file_path(path: PathBuf) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path);
    }
    std::env::current_exe()
        .map(|exe| exe.with_file_name(path))
        .map_err(|error| error.to_string())
}

fn run(ctx: &egui::Context, commands: &Receiver<Command>, events: &Sender<Event>) {
    let notify = |event| {
        if events.send(event).is_ok() {
            ctx.request_repaint();
        }
    };
    let mut signature = None;
    let mut scan = |force| {
        let result = corsair_devices::interfaces().map_err(|error| error.to_string());
        // The debug form includes paths, so swapping identical devices also invalidates identity.
        let next = format!("{result:?}");
        if force || signature.as_ref() != Some(&next) {
            signature = Some(next);
            notify(Event::Usb(result));
        }
    };
    scan(true);
    let mut stream: Option<corsair_devices::Analog> = None;
    let mut digital: Option<DigitalKeys> = None;
    let mut prior = Vec::<KeyTravel>::new();
    let mut next_scan = Instant::now() + Duration::from_secs(3);
    let mut next_sample = Instant::now();
    loop {
        let deadline = if stream.is_some() {
            next_sample
        } else {
            next_scan
        };
        match commands.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Command::Exit) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Command::Scan) => {
                if stream.is_none() {
                    scan(true);
                    next_scan = Instant::now() + Duration::from_secs(3);
                }
            }
            Ok(Command::Read) => {
                if stream.take().is_some() {
                    digital = None;
                    notify(Event::Monitoring(false));
                }
                let result = Device::connect()
                    .map(|mut device| {
                        let identity = device.identity().clone();
                        let polling_hz = match device.polling_rate() {
                            Ok(hz) => Some(hz),
                            Err(error) => {
                                notify(Event::Notice(format!("Polling: {error}")));
                                None
                            }
                        };
                        DeviceSnapshot {
                            identity,
                            polling_hz,
                        }
                    })
                    .map_err(|error| error.to_string());
                notify(Event::Snapshot(result));
            }
            Ok(Command::ProfileSlots) => {
                let result = Device::connect()
                    .and_then(|mut device| device.profile_slots())
                    .map_err(|error| error.to_string());
                notify(Event::ProfileSlots(result));
            }
            Ok(Command::ActuationTable(slot)) => {
                let result = read_actuation(slot).and_then(|(identity, table)| {
                    ActuationBackup::new(identity, table).map_err(|error| error.to_string())
                });
                notify(Event::ActuationTable(result));
            }
            Ok(Command::OpenActuationBackup(path)) => {
                let result = actuation_file_path(path).and_then(|path| {
                    ActuationBackup::load(&path).map_err(|error| error.to_string())
                });
                notify(Event::ActuationBackupOpened(result));
            }
            Ok(Command::ExportActuationBackup(path, backup)) => {
                let result = actuation_file_path(path)
                    .and_then(|path| backup.export(&path).map_err(|error| error.to_string()));
                notify(Event::ActuationBackupExported(result));
            }
            Ok(Command::VerifyActuation(backup)) => {
                let result =
                    read_actuation(backup.table().profile.slot).and_then(|(identity, table)| {
                        backup
                            .verify(&identity, &table)
                            .map_err(|error| error.to_string())
                    });
                notify(Event::ActuationVerified(result));
            }
            Ok(Command::Start) => {
                if stream.is_some() {
                    continue;
                }
                let result = Device::connect().and_then(|device| {
                    let identity = device.identity().clone();
                    let analog = device.analog()?;
                    Ok((identity, analog))
                });
                match result {
                    Ok((identity, analog)) => {
                        prior.clear();
                        digital = match DigitalKeys::connect(&identity) {
                            Ok(reader) => Some(reader),
                            Err(error) => {
                                notify(Event::Notice(format!("Key presses: {error}")));
                                None
                            }
                        };
                        next_sample = Instant::now();
                        stream = Some(analog);
                        notify(Event::Snapshot(Ok(DeviceSnapshot {
                            identity,
                            polling_hz: None,
                        })));
                        notify(Event::Monitoring(true));
                    }
                    Err(error) => {
                        notify(Event::Monitoring(false));
                        notify(Event::Notice(error.to_string()));
                    }
                }
            }
            Ok(Command::Stop) => {
                stream = None;
                digital = None;
                prior.clear();
                next_scan = Instant::now();
                notify(Event::Monitoring(false));
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(analog) = &mut stream {
                    next_sample = Instant::now() + Duration::from_millis(34);
                    match analog.sample() {
                        Ok(items)
                            if items.len() != prior.len()
                                || items
                                    .iter()
                                    .zip(&prior)
                                    .any(|(a, b)| a.tenths_mm != b.tenths_mm) =>
                        {
                            prior = items.clone();
                            notify(Event::Samples(items));
                        }
                        Ok(_) => {}
                        Err(error) => {
                            stream = None;
                            digital = None;
                            prior.clear();
                            next_scan = Instant::now();
                            notify(Event::Monitoring(false));
                            notify(Event::Notice(error.to_string()));
                        }
                    }
                    if let Some(reader) = &digital {
                        match reader.sample() {
                            Ok(Some(pressed)) => notify(Event::Pressed(pressed)),
                            Ok(None) => {}
                            Err(error) => {
                                digital = None;
                                notify(Event::Pressed(Vec::new()));
                                notify(Event::Notice(format!("Key presses: {error}")));
                            }
                        }
                    }
                } else {
                    scan(false);
                    next_scan = Instant::now() + Duration::from_secs(3);
                }
            }
        }
    }
}
