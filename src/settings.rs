//! What SharkViewer remembers between sessions: the device, its mode, the
//! sound, the window. Opening SharkViewer goes straight back to all of it.
//!
//! Stored as `clave=valor` lines in `ajustes.txt` inside the user's
//! configuration folder (`%APPDATA%\SharkViewer` on Windows).

use std::path::{Path, PathBuf};

use crate::i18n::{self, Language};
use crate::video::VideoMode;

/// The language the user chose for the interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LanguageChoice {
    /// The one of the system.
    #[default]
    Auto,
    Spanish,
    English,
}

impl LanguageChoice {
    pub fn language(self) -> Language {
        match self {
            LanguageChoice::Auto => i18n::system_language(),
            LanguageChoice::Spanish => Language::Spanish,
            LanguageChoice::English => Language::English,
        }
    }

    fn code(self) -> &'static str {
        match self {
            LanguageChoice::Auto => "auto",
            LanguageChoice::Spanish => "es",
            LanguageChoice::English => "en",
        }
    }
}

/// Which sound input plays with the picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AudioInput {
    /// The one that belongs to the video device, found by its name.
    #[default]
    Automatic,
    /// No sound.
    Off,
    Named(String),
}

/// Where the sound is heard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AudioOutput {
    /// The output Windows uses.
    #[default]
    Default,
    /// Nowhere: the sound is only recorded (for whoever already hears the
    /// console some other way, or does not want to).
    Silent,
    Named(String),
}

/// How much detail a recording keeps (and how large the file grows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    High,
    Medium,
    Light,
}

impl Quality {
    fn code(self) -> &'static str {
        match self {
            Quality::High => "alta",
            Quality::Medium => "media",
            Quality::Light => "ligera",
        }
    }

    /// Bits per pixel and frame: about 20 Mbit/s for 1080p60 in high quality.
    fn bits_per_pixel(self) -> f64 {
        match self {
            Quality::High => 0.16,
            Quality::Medium => 0.10,
            Quality::Light => 0.05,
        }
    }

    /// Bits per second for a picture of this size and rate.
    pub fn bitrate(self, width: u32, height: u32, fps: f64) -> u32 {
        let bits = width as f64 * height as f64 * fps.max(1.0) * self.bits_per_pixel();
        bits.clamp(2_000_000.0, 100_000_000.0) as u32
    }
}

/// Position and size of the window on the desktop, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub language: LanguageChoice,
    /// The video device: its system id and its name (to find it again if
    /// it is plugged into another port).
    pub device_id: String,
    pub device_name: String,
    /// The mode chosen by the user; `None` for the best one.
    pub mode: Option<VideoMode>,
    pub audio_input: AudioInput,
    pub audio_output: AudioOutput,
    /// 0 to 100.
    pub volume: u32,
    pub muted: bool,
    pub fullscreen: bool,
    pub window: Option<WindowPlace>,
    /// Wait for the screen's refresh before showing a picture: no tearing,
    /// at the cost of a little delay.
    pub vsync: bool,
    /// The interface is shown on opening.
    pub show_interface: bool,
    /// Where recordings go; `None` for the Videos folder.
    pub record_folder: Option<PathBuf>,
    pub quality: Quality,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: LanguageChoice::Auto,
            device_id: String::new(),
            device_name: String::new(),
            mode: None,
            audio_input: AudioInput::Automatic,
            audio_output: AudioOutput::Default,
            volume: 100,
            muted: false,
            fullscreen: false,
            window: None,
            vsync: true,
            show_interface: true,
            record_folder: None,
            quality: Quality::High,
        }
    }
}

/// Where every Shark app keeps its own folder, inside the user's data folder.
const DATA_FOLDER: &str = "KyoSumiVT";
const APP_FOLDER: &str = "SharkViewer";
const SETTINGS_FILE: &str = "ajustes.txt";

/// The user's data folder: `%APPDATA%` on Windows.
fn data_base() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}

/// SharkViewer's own folder for settings (`%APPDATA%\KyoSumiVT\SharkViewer`),
/// created on demand.
pub fn config_dir() -> Option<PathBuf> {
    let dir = data_base()?.join(DATA_FOLDER).join(APP_FOLDER);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Version 0.1.0 kept its settings in `%APPDATA%\SharkViewer`; they move to
/// the family's folder. Call it once on starting, before anything reads or
/// writes the settings.
pub fn move_old_folder() {
    if let Some(base) = data_base() {
        move_folder(&base.join(APP_FOLDER), &base.join(DATA_FOLDER).join(APP_FOLDER));
    }
}

/// Moves `old` to `new`. If `new` already exists, or the folder cannot be
/// moved whole, only the settings file is carried over, and only when `new`
/// has none: settings are never lost and never overwritten.
fn move_folder(old: &Path, new: &Path) {
    if !old.is_dir() {
        return;
    }
    if !new.exists() {
        if let Some(parent) = new.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(old, new).is_ok() {
            return;
        }
    }
    let (old_file, new_file) = (old.join(SETTINGS_FILE), new.join(SETTINGS_FILE));
    if old_file.is_file() && !new_file.exists() && std::fs::create_dir_all(new).is_ok() && std::fs::copy(&old_file, &new_file).is_ok() {
        let _ = std::fs::remove_file(&old_file);
        // Fails, and keeps the folder, when anything else is in it.
        let _ = std::fs::remove_dir(old);
    }
}

fn flag(value: &str) -> Option<bool> {
    match value.trim() {
        "1" | "si" | "sí" => Some(true),
        "0" | "no" => Some(false),
        _ => None,
    }
}

/// Values are kept on one line: line breaks would end them.
fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

impl Settings {
    pub fn to_text(&self) -> String {
        let bit = |on: bool| if on { 1 } else { 0 };
        let audio_input = match &self.audio_input {
            AudioInput::Automatic => String::new(),
            AudioInput::Off => "-".into(),
            AudioInput::Named(name) => one_line(name),
        };
        let audio_output = match &self.audio_output {
            AudioOutput::Default => String::new(),
            AudioOutput::Silent => "-".into(),
            AudioOutput::Named(name) => one_line(name),
        };
        let window = self.window.map(|w| format!("{},{},{},{}", w.x, w.y, w.width, w.height)).unwrap_or_default();
        format!(
            "idioma={}\nvideo_id={}\nvideo_nombre={}\nformato={}\naudio_entrada={}\naudio_salida={}\nvolumen={}\nsilencio={}\npantalla_completa={}\nventana={}\nvsync={}\ninterfaz={}\ncarpeta_grabaciones={}\ncalidad={}\n",
            self.language.code(),
            one_line(&self.device_id),
            one_line(&self.device_name),
            self.mode.map(|mode| mode.code()).unwrap_or_default(),
            audio_input,
            audio_output,
            self.volume,
            bit(self.muted),
            bit(self.fullscreen),
            window,
            bit(self.vsync),
            bit(self.show_interface),
            self.record_folder.as_ref().map(|folder| one_line(&folder.to_string_lossy())).unwrap_or_default(),
            self.quality.code(),
        )
    }

    /// Reads settings, ignoring lines it does not understand.
    pub fn from_text(text: &str) -> Settings {
        let mut settings = Settings::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let raw = value.trim();
            match key.trim() {
                "idioma" => {
                    settings.language = match raw {
                        "es" => LanguageChoice::Spanish,
                        "en" => LanguageChoice::English,
                        _ => LanguageChoice::Auto,
                    }
                }
                "video_id" => settings.device_id = raw.to_string(),
                "video_nombre" => settings.device_name = raw.to_string(),
                "formato" => settings.mode = VideoMode::parse(raw),
                "audio_entrada" => {
                    settings.audio_input = match raw {
                        "" => AudioInput::Automatic,
                        "-" => AudioInput::Off,
                        name => AudioInput::Named(name.to_string()),
                    }
                }
                "audio_salida" => {
                    settings.audio_output = match raw {
                        "" => AudioOutput::Default,
                        "-" => AudioOutput::Silent,
                        name => AudioOutput::Named(name.to_string()),
                    }
                }
                "carpeta_grabaciones" => settings.record_folder = (!raw.is_empty()).then(|| PathBuf::from(raw)),
                "calidad" => {
                    settings.quality = match raw {
                        "media" => Quality::Medium,
                        "ligera" => Quality::Light,
                        _ => Quality::High,
                    }
                }
                "volumen" => {
                    if let Ok(volume) = raw.parse::<u32>() {
                        settings.volume = volume.min(100);
                    }
                }
                "ventana" => {
                    let numbers: Vec<f32> = raw.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                    if let [x, y, width, height] = numbers[..] {
                        if width >= 100.0 && height >= 100.0 && x.is_finite() && y.is_finite() {
                            settings.window = Some(WindowPlace { x, y, width, height });
                        }
                    }
                }
                key => {
                    let Some(on) = flag(raw) else { continue };
                    match key {
                        "silencio" => settings.muted = on,
                        "pantalla_completa" => settings.fullscreen = on,
                        "vsync" => settings.vsync = on,
                        "interfaz" => settings.show_interface = on,
                        _ => {}
                    }
                }
            }
        }
        settings
    }

    pub fn load() -> Settings {
        config_dir()
            .and_then(|dir| std::fs::read_to_string(dir.join(SETTINGS_FILE)).ok())
            .map(|text| Settings::from_text(&text))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(dir) = config_dir() {
            let _ = std::fs::write(dir.join(SETTINGS_FILE), self.to_text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::Subtype;

    #[test]
    fn settings_survive_a_round_trip() {
        let settings = Settings {
            language: LanguageChoice::English,
            device_id: "\\\\?\\usb#vid_0fd9&pid_009b#{guid}\\global".into(),
            device_name: "Game Capture 4K S".into(),
            mode: Some(VideoMode { width: 1920, height: 1080, fps_num: 60000, fps_den: 1001, subtype: Subtype::Nv12 }),
            audio_input: AudioInput::Named("Digital Audio Interface (Game Capture 4K S)".into()),
            audio_output: AudioOutput::Named("Auriculares (USB)".into()),
            volume: 75,
            muted: true,
            fullscreen: true,
            window: Some(WindowPlace { x: -1920.0, y: 0.0, width: 1280.0, height: 720.0 }),
            vsync: false,
            show_interface: false,
            record_folder: Some(PathBuf::from("D:\\Grabaciones\\Xbox")),
            quality: Quality::Light,
        };
        assert_eq!(Settings::from_text(&settings.to_text()), settings);
        let off = Settings { audio_input: AudioInput::Off, audio_output: AudioOutput::Silent, quality: Quality::Medium, ..Settings::default() };
        assert_eq!(Settings::from_text(&off.to_text()), off);
    }

    #[test]
    fn unknown_or_broken_lines_keep_the_defaults() {
        let settings = Settings::from_text("otra=1\nvolumen=muchísimo\nventana=1,2\nsilencio=quizá\nvsync=0\nsin igual");
        assert_eq!(settings, Settings { vsync: false, ..Settings::default() });
        assert_eq!(Settings::from_text("volumen=250").volume, 100);
    }

    #[test]
    fn bitrates_follow_size_rate_and_quality() {
        assert_eq!(Quality::High.bitrate(1920, 1080, 60.0) / 1_000_000, 19);
        assert!(Quality::Light.bitrate(1920, 1080, 60.0) < Quality::Medium.bitrate(1920, 1080, 60.0));
        assert_eq!(Quality::Light.bitrate(320, 240, 30.0), 2_000_000, "nunca menos de 2 Mbit/s");
        assert_eq!(Quality::High.bitrate(7680, 4320, 120.0), 100_000_000, "ni más de 100");
    }

    #[test]
    fn the_default_is_ready_for_a_first_run() {
        assert_eq!(Settings::from_text(""), Settings::default());
        assert!(Settings::default().show_interface);
    }

    /// A fresh folder for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sharkviewer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_old_folder_moves_whole() {
        let base = scratch("mover");
        let (old, new) = (base.join("SharkViewer"), base.join("KyoSumiVT").join("SharkViewer"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(SETTINGS_FILE), "volumen=40\n").unwrap();
        move_folder(&old, &new);
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(new.join(SETTINGS_FILE)).unwrap(), "volumen=40\n");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn settings_already_in_the_new_folder_are_not_overwritten() {
        let base = scratch("no-pisar");
        let (old, new) = (base.join("SharkViewer"), base.join("KyoSumiVT").join("SharkViewer"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join(SETTINGS_FILE), "volumen=40\n").unwrap();
        std::fs::write(new.join(SETTINGS_FILE), "volumen=90\n").unwrap();
        move_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join(SETTINGS_FILE)).unwrap(), "volumen=90\n");
        assert!(old.join(SETTINGS_FILE).exists(), "lo antiguo se queda donde estaba");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn an_empty_new_folder_still_gets_the_old_settings() {
        let base = scratch("vacia");
        let (old, new) = (base.join("SharkViewer"), base.join("KyoSumiVT").join("SharkViewer"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join(SETTINGS_FILE), "volumen=40\n").unwrap();
        move_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join(SETTINGS_FILE)).unwrap(), "volumen=40\n");
        assert!(!old.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn without_an_old_folder_nothing_happens() {
        let base = scratch("nada");
        let new = base.join("KyoSumiVT").join("SharkViewer");
        move_folder(&base.join("SharkViewer"), &new);
        assert!(!new.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
