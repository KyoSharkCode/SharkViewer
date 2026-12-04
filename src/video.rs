//! Video modes a capture device offers, and which one to use.
//!
//! A mode is a size, a frame rate and a pixel format. Devices list the same
//! size and rate several times, once per format: the interface shows each
//! size and rate once, with the format that costs least to show.

use crate::i18n::{self, Language};

/// How the pixels of a mode are stored, as the device sends them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Subtype {
    /// 4:2:0 YUV in two planes: what most capture devices send.
    Nv12,
    /// 4:2:2 YUV packed in one plane.
    Yuy2,
    /// 8-bit BGRX.
    Rgb32,
    /// Compressed (Motion JPEG): Windows decodes it, at some cost in latency.
    Mjpg,
    /// Anything else, by its FourCC. Not shown.
    Other(u32),
}

impl Subtype {
    /// Lower is better: uncompressed formats show sooner and cost less.
    pub fn preference(self) -> u8 {
        match self {
            Subtype::Nv12 => 0,
            Subtype::Yuy2 => 1,
            Subtype::Rgb32 => 2,
            Subtype::Mjpg => 3,
            Subtype::Other(_) => 9,
        }
    }

    pub fn is_supported(self) -> bool {
        !matches!(self, Subtype::Other(_))
    }

    pub fn code(self) -> String {
        match self {
            Subtype::Nv12 => "NV12".into(),
            Subtype::Yuy2 => "YUY2".into(),
            Subtype::Rgb32 => "RGB32".into(),
            Subtype::Mjpg => "MJPG".into(),
            Subtype::Other(fourcc) => format!("0x{fourcc:08X}"),
        }
    }

    pub fn parse(text: &str) -> Option<Subtype> {
        Some(match text.trim() {
            "NV12" => Subtype::Nv12,
            "YUY2" => Subtype::Yuy2,
            "RGB32" => Subtype::Rgb32,
            "MJPG" => Subtype::Mjpg,
            other => Subtype::Other(u32::from_str_radix(other.strip_prefix("0x")?, 16).ok()?),
        })
    }

    /// From the FourCC Windows uses for it (the first field of the format GUID).
    pub fn from_fourcc(fourcc: u32) -> Subtype {
        match &fourcc.to_le_bytes() {
            b"NV12" => Subtype::Nv12,
            b"YUY2" => Subtype::Yuy2,
            b"MJPG" => Subtype::Mjpg,
            // MFVideoFormat_RGB32 is D3DFMT_X8R8G8B8, number 22.
            _ if fourcc == 22 => Subtype::Rgb32,
            _ => Subtype::Other(fourcc),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VideoMode {
    pub width: u32,
    pub height: u32,
    /// Frame rate as a fraction (59.94 is 60000/1001).
    pub fps_num: u32,
    pub fps_den: u32,
    pub subtype: Subtype,
}

impl VideoMode {
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 {
            0.0
        } else {
            self.fps_num as f64 / self.fps_den as f64
        }
    }

    fn area(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Same size and frame rate (whatever the format).
    pub fn same_picture(&self, other: &VideoMode) -> bool {
        self.width == other.width && self.height == other.height && (self.fps() - other.fps()).abs() < 0.01
    }

    /// How it is kept in the settings: `1920x1080@60000/1001:NV12`.
    pub fn code(&self) -> String {
        format!("{}x{}@{}/{}:{}", self.width, self.height, self.fps_num, self.fps_den, self.subtype.code())
    }

    pub fn parse(text: &str) -> Option<VideoMode> {
        let (size, rest) = text.trim().split_once('@')?;
        let (width, height) = size.split_once('x')?;
        let (rate, subtype) = rest.split_once(':')?;
        let (fps_num, fps_den) = rate.split_once('/')?;
        Some(VideoMode {
            width: width.parse().ok()?,
            height: height.parse().ok()?,
            fps_num: fps_num.parse().ok()?,
            fps_den: fps_den.parse().ok()?,
            subtype: Subtype::parse(subtype)?,
        })
    }

    /// The frame rate as people say it: `60`, or `59,94` when it is not whole.
    pub fn fps_label(&self) -> String {
        fps_label(self.fps())
    }

    /// `1920 × 1080 · 60 fps`.
    pub fn label(&self) -> String {
        format!("{} × {} · {} fps", self.width, self.height, self.fps_label())
    }
}

/// A frame rate as people say it: `60`, or `59,94` when it is not whole.
pub fn fps_label(fps: f64) -> String {
    let text = if (fps - fps.round()).abs() < 0.01 { format!("{}", fps.round() as u64) } else { format!("{fps:.2}") };
    match i18n::language() {
        Language::Spanish => text.replace('.', ","),
        Language::English => text,
    }
}

/// The modes worth showing: each size and rate once, with its best format,
/// from the largest and fastest down.
pub fn simplify(modes: &[VideoMode]) -> Vec<VideoMode> {
    let mut best: Vec<VideoMode> = Vec::new();
    for mode in modes.iter().filter(|mode| mode.subtype.is_supported() && mode.width > 0 && mode.height > 0) {
        match best.iter_mut().find(|kept| kept.same_picture(mode)) {
            Some(kept) if mode.subtype.preference() < kept.subtype.preference() => *kept = *mode,
            Some(_) => {}
            None => best.push(*mode),
        }
    }
    best.sort_by(|a, b| b.area().cmp(&a.area()).then(b.fps().total_cmp(&a.fps())));
    best
}

/// The mode to use when the user has not chosen one: 1920 × 1080 at the
/// fastest rate up to 60 fps (a console sends 60; asking the device for more
/// only repeats frames). Without 1080p, the largest picture at the best rate.
pub fn default_choice(modes: &[VideoMode]) -> Option<VideoMode> {
    let modes = simplify(modes);
    let full_hd = modes.iter().filter(|mode| mode.width == 1920 && mode.height == 1080);
    let up_to_60 = |mode: &&VideoMode| mode.fps() <= 60.5;
    full_hd
        .clone()
        .filter(up_to_60)
        .max_by(|a, b| a.fps().total_cmp(&b.fps()))
        .or_else(|| full_hd.max_by(|a, b| a.fps().total_cmp(&b.fps())))
        .or_else(|| modes.iter().filter(up_to_60).max_by(|a, b| a.area().cmp(&b.area()).then(a.fps().total_cmp(&b.fps()))))
        .or_else(|| modes.first())
        .copied()
}

/// The mode to use: the one the user chose if the device still offers it (in
/// any format), otherwise the default.
pub fn choose(modes: &[VideoMode], wanted: Option<&VideoMode>) -> Option<VideoMode> {
    if let Some(wanted) = wanted {
        if let Some(exact) = modes.iter().find(|mode| *mode == wanted) {
            return Some(*exact);
        }
        if let Some(similar) = simplify(modes).into_iter().find(|mode| mode.same_picture(wanted)) {
            return Some(similar);
        }
    }
    default_choice(modes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32, fps: u32, subtype: Subtype) -> VideoMode {
        VideoMode { width, height, fps_num: fps, fps_den: 1, subtype }
    }

    #[test]
    fn codes_survive_a_round_trip() {
        let modes = [
            mode(1920, 1080, 60, Subtype::Nv12),
            VideoMode { width: 1280, height: 720, fps_num: 60000, fps_den: 1001, subtype: Subtype::Mjpg },
            mode(640, 480, 30, Subtype::Other(0x3231_5659)),
        ];
        for mode in modes {
            assert_eq!(VideoMode::parse(&mode.code()), Some(mode));
        }
        assert_eq!(VideoMode::parse("1920x1080@60"), None);
        assert_eq!(VideoMode::parse(""), None);
    }

    #[test]
    fn fourcc_names_the_formats() {
        assert_eq!(Subtype::from_fourcc(u32::from_le_bytes(*b"NV12")), Subtype::Nv12);
        assert_eq!(Subtype::from_fourcc(u32::from_le_bytes(*b"YUY2")), Subtype::Yuy2);
        assert_eq!(Subtype::from_fourcc(u32::from_le_bytes(*b"MJPG")), Subtype::Mjpg);
        assert_eq!(Subtype::from_fourcc(22), Subtype::Rgb32);
        assert_eq!(Subtype::from_fourcc(7), Subtype::Other(7));
    }

    #[test]
    fn each_picture_once_with_its_best_format() {
        let modes = [
            mode(1280, 720, 60, Subtype::Mjpg),
            mode(1920, 1080, 60, Subtype::Mjpg),
            mode(1920, 1080, 60, Subtype::Yuy2),
            mode(1920, 1080, 60, Subtype::Nv12),
            mode(1920, 1080, 30, Subtype::Nv12),
            mode(1920, 1080, 60, Subtype::Other(1)),
        ];
        assert_eq!(
            simplify(&modes),
            vec![mode(1920, 1080, 60, Subtype::Nv12), mode(1920, 1080, 30, Subtype::Nv12), mode(1280, 720, 60, Subtype::Mjpg)]
        );
    }

    #[test]
    fn the_default_is_1080p_up_to_60() {
        let modes = [
            mode(3840, 2160, 60, Subtype::Nv12),
            mode(1920, 1080, 120, Subtype::Nv12),
            mode(1920, 1080, 60, Subtype::Yuy2),
            mode(1920, 1080, 30, Subtype::Nv12),
        ];
        assert_eq!(default_choice(&modes), Some(mode(1920, 1080, 60, Subtype::Yuy2)));
        // Only faster than 60 at 1080p: still 1080p.
        assert_eq!(default_choice(&[mode(1920, 1080, 120, Subtype::Nv12), mode(1280, 720, 60, Subtype::Nv12)]), Some(mode(1920, 1080, 120, Subtype::Nv12)));
        // No 1080p: the largest picture.
        assert_eq!(default_choice(&[mode(1280, 720, 60, Subtype::Nv12), mode(640, 480, 60, Subtype::Nv12)]), Some(mode(1280, 720, 60, Subtype::Nv12)));
        assert_eq!(default_choice(&[]), None);
    }

    #[test]
    fn the_chosen_mode_wins_while_it_exists() {
        let modes = [mode(3840, 2160, 60, Subtype::Nv12), mode(1920, 1080, 60, Subtype::Nv12), mode(1920, 1080, 120, Subtype::Yuy2)];
        let wanted = mode(1920, 1080, 120, Subtype::Yuy2);
        assert_eq!(choose(&modes, Some(&wanted)), Some(wanted));
        // Same picture in another format.
        assert_eq!(choose(&modes, Some(&mode(3840, 2160, 60, Subtype::Mjpg))), Some(mode(3840, 2160, 60, Subtype::Nv12)));
        // Gone: the default.
        assert_eq!(choose(&modes, Some(&mode(2560, 1440, 60, Subtype::Nv12))), Some(mode(1920, 1080, 60, Subtype::Nv12)));
    }

    #[test]
    fn rates_read_like_people_say_them() {
        i18n::set_language(Language::Spanish);
        assert_eq!(mode(1920, 1080, 60, Subtype::Nv12).label(), "1920 × 1080 · 60 fps");
        assert_eq!(fps_label(60000.0 / 1001.0), "59,94");
    }
}
