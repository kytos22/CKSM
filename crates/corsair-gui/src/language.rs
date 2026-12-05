use corsair_profiles::Layout;
use std::{
    env,
    fmt::Display,
    fs,
    io::{self, Write},
    path::PathBuf,
    time::SystemTime,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Spanish,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Spanish];

    pub fn text(self, english: &'static str, spanish: &'static str) -> &'static str {
        match self {
            Self::English => english,
            Self::Spanish => spanish,
        }
    }

    pub fn name(self) -> &'static str {
        self.text("English", "Español")
    }

    pub fn distance(self, tenths_mm: u8) -> String {
        let separator = self.text(".", ",");
        format!("{}{separator}{} mm", tenths_mm / 10, tenths_mm % 10)
    }

    pub fn format_change(self, before: impl Display, after: impl Display) -> String {
        let to = self.text("to", "a");
        format!("{before} {to} {after}")
    }

    pub fn relative_time(self, time: SystemTime) -> String {
        let seconds = time.elapsed().unwrap_or_default().as_secs();
        let (amount, unit_en, unit_es) = match seconds {
            0..=59 => (seconds, "sec ago", "s"),
            60..=3_599 => (seconds / 60, "min ago", "min"),
            3_600..=86_399 => (seconds / 3_600, "hr ago", "h"),
            86_400..=172_799 => return self.text("1 day ago", "hace 1 día").to_owned(),
            _ => (seconds / 86_400, "days ago", "días"),
        };
        match self {
            Self::English => format!("{amount} {unit_en}"),
            Self::Spanish => format!("hace {amount} {unit_es}"),
        }
    }

    pub fn layout_label(self, layout: Layout) -> &'static str {
        match layout {
            Layout::IsoEs => self.text("Spanish ISO", "ISO español"),
            _ => layout.label(),
        }
    }

    fn preference_path() -> io::Result<PathBuf> {
        Ok(env::current_exe()?.with_file_name("spm-language.txt"))
    }

    pub fn load() -> Self {
        let preference = Self::preference_path().and_then(|path| match fs::read_to_string(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::read_to_string(path.with_file_name("cksm-language.txt"))
            }
            result => result,
        });
        match preference.as_deref().map(str::trim) {
            Ok("es") => Self::Spanish,
            _ => Self::default(),
        }
    }

    pub fn save(self) -> io::Result<()> {
        let path = Self::preference_path()?;
        let mut file = tempfile::NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| io::Error::other("The executable has no parent folder"))?,
        )?;
        writeln!(file, "{}", self.text("en", "es"))?;
        file.persist(path).map_err(|err| err.error)?;
        Ok(())
    }
}
