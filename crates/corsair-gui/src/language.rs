use corsair_profiles::Layout;
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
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

    pub fn layout_label(self, layout: Layout) -> &'static str {
        match layout {
            Layout::IsoEs => self.text("Spanish ISO", "ISO español"),
            _ => layout.label(),
        }
    }

    fn preference_path() -> io::Result<PathBuf> {
        Ok(env::current_exe()?.with_file_name("cksm-language.txt"))
    }

    pub fn load() -> Self {
        match Self::preference_path()
            .and_then(fs::read_to_string)
            .as_deref()
            .map(str::trim)
        {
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
