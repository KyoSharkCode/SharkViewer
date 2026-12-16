//! The window: the picture fills it, and the interface (the bar on top and
//! the settings panel) floats over it until it is hidden with H.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CursorIcon, Key, Layout, Rect, RichText, Stroke, StrokeKind, Ui, ViewportCommand};
use eframe::egui_wgpu::{self, wgpu};
use sharkviewer::audio::{self, Controls, Session};
use sharkviewer::capture::{self, Capture, DeviceInfo, State};
use sharkviewer::frame::{Colorimetry, FrameSlot};
use sharkviewer::i18n::{self, tr, trf};
use sharkviewer::record::{self, Plan, Recorder, Tap, VideoFormat};
use sharkviewer::settings::{AudioInput, AudioOutput, LanguageChoice, Quality, Settings, WindowPlace};
use sharkviewer::video::{self, Subtype, VideoMode};

use crate::render::{VideoCallback, VideoGpu};
use crate::shell;
use crate::theme;
use crate::widgets;

/// Height of the bar on top.
const BAR_HEIGHT: f32 = 46.0;
/// Width of the settings panel.
const PANEL_WIDTH: f32 = 320.0;
/// Without moving the mouse this long, the pointer hides over the picture.
const POINTER_IDLE: Duration = Duration::from_secs(2);
/// A picture older than this means the signal stopped.
const SIGNAL_TIMEOUT: Duration = Duration::from_millis(1500);
/// Settings are written this long after the last change.
const SAVE_DELAY: Duration = Duration::from_secs(1);
/// The code, the issues and the licences.
const REPO: &str = "https://github.com/KyoSharkCode/SharkViewer";
/// After a failure, the sound tries again this often.
const AUDIO_RETRY: Duration = Duration::from_secs(3);

pub struct ViewerApp {
    settings: Settings,
    /// The settings as last written to disk.
    saved: Settings,
    changed_at: Option<Instant>,

    slot: Arc<FrameSlot>,
    wake: Arc<dyn Fn() + Send + Sync>,
    capture: Option<Capture>,
    devices: Vec<DeviceInfo>,

    controls: Arc<Controls>,
    audio: Option<Session>,
    audio_error: Option<String>,
    audio_retry_at: Option<Instant>,
    audio_inputs: Vec<String>,
    audio_outputs: Vec<String>,
    /// While recording, where the sound input sends a copy.
    audio_tap: Arc<Mutex<Option<Tap>>>,

    recorder: Option<Recorder>,
    /// A recording being finished on another thread, and its result.
    saving: Option<mpsc::Receiver<Result<PathBuf, String>>>,

    /// The bar and the panel are shown.
    interface: bool,
    panel_open: bool,
    shortcuts_open: bool,
    toast: Option<(String, Instant)>,
    pointer_moved_at: Instant,

    /// Direct3D 12 renders: it can show pictures in "mailbox" mode.
    dx12: bool,
    applied_vsync: Option<bool>,
    logo: egui::TextureHandle,
    show_request: Arc<AtomicBool>,
    _instance: Option<shell::Instance>,
}

fn language_options() -> Vec<String> {
    vec![tr("Automático (el de Windows)", "Automatic (Windows’)").into(), "Español".into(), "English".into()]
}

impl ViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings, instance: Option<shell::Instance>) -> Self {
        let ctx = cc.egui_ctx.clone();
        theme::install(&ctx);
        i18n::set_language(settings.language.language());

        let render_state = cc.wgpu_render_state.as_ref().expect("SharkViewer dibuja con wgpu");
        VideoGpu::install(render_state);
        let dx12 = render_state.adapter.get_info().backend == wgpu::Backend::Dx12;

        let logo = {
            let image = image::load_from_memory(include_bytes!("../assets/icons/sharkviewer.png")).expect("icono incrustado válido");
            let image = image.resize(64, 64, image::imageops::FilterType::Lanczos3).into_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            ctx.load_texture("logo", pixels, egui::TextureOptions::LINEAR)
        };

        let show_request = Arc::new(AtomicBool::new(false));
        if let Some(instance) = &instance {
            instance.listen(show_request.clone(), ctx.clone());
        }

        let wake_ctx = ctx.clone();
        let mut app = ViewerApp {
            saved: settings.clone(),
            controls: Arc::new(Controls::new(settings.volume, settings.muted)),
            interface: settings.show_interface,
            settings,
            changed_at: None,
            slot: Arc::new(FrameSlot::default()),
            wake: Arc::new(move || wake_ctx.request_repaint()),
            capture: None,
            devices: Vec::new(),
            audio: None,
            audio_error: None,
            audio_retry_at: None,
            audio_inputs: Vec::new(),
            audio_outputs: Vec::new(),
            audio_tap: Arc::new(Mutex::new(None)),
            recorder: None,
            saving: None,
            panel_open: false,
            shortcuts_open: false,
            toast: None,
            pointer_moved_at: Instant::now(),
            dx12,
            applied_vsync: None,
            logo,
            show_request,
            _instance: instance,
        };
        app.refresh_devices();
        app.refresh_audio_devices();

        // The device of last time, even if it is not plugged in yet: the
        // capture thread waits for it. The first time, the likeliest one.
        if app.settings.device_name.is_empty() {
            if let Some(device) = capture::preferred(&app.devices).cloned() {
                app.settings.device_id = device.id;
                app.settings.device_name = device.name;
            }
            // First run: everything at hand.
            app.interface = true;
            app.panel_open = true;
        } else if let Some(device) = capture::find_saved(&app.devices, &app.settings.device_id, &app.settings.device_name) {
            // Same device on another port: its id changed.
            app.settings.device_id = device.id.clone();
        }
        app.start_capture();
        app.start_audio();
        if !app.interface {
            app.show_toast(tr("Pulsa H para mostrar la interfaz", "Press H to show the interface"));
        }
        app
    }

    // --- Devices -------------------------------------------------------------

    fn refresh_devices(&mut self) {
        self.devices = capture::list_devices();
    }

    fn refresh_audio_devices(&mut self) {
        self.audio_inputs = audio::input_names();
        self.audio_outputs = audio::output_names();
    }

    fn current_device(&self) -> Option<DeviceInfo> {
        (!self.settings.device_name.is_empty())
            .then(|| DeviceInfo { id: self.settings.device_id.clone(), name: self.settings.device_name.clone() })
    }

    fn start_capture(&mut self) {
        // The previous capture lets go of its device first.
        self.capture = None;
        if let Some(device) = self.current_device() {
            self.capture = Some(Capture::start(device, self.settings.mode, self.slot.clone(), self.wake.clone()));
        }
    }

    /// The sound input that goes with the picture now.
    fn audio_input_name(&self) -> Option<String> {
        match &self.settings.audio_input {
            AudioInput::Off => None,
            AudioInput::Named(name) => Some(name.clone()),
            AudioInput::Automatic => audio::matching_input(&self.settings.device_name, &self.audio_inputs).cloned(),
        }
    }

    fn start_audio(&mut self) {
        self.audio = None;
        self.audio_error = None;
        self.audio_retry_at = None;
        if self.settings.audio_input == AudioInput::Off {
            return;
        }
        let Some(input) = self.audio_input_name() else {
            if !self.settings.device_name.is_empty() {
                self.audio_error = Some(trf(
                    "No encuentro el audio de «{}». Elígelo en «Entrada de audio».",
                    "Can't find the audio of “{}”. Choose it in “Audio input”.",
                    &[&self.settings.device_name],
                ));
                self.audio_retry_at = Some(Instant::now() + AUDIO_RETRY);
            }
            return;
        };
        match Session::start(&input, &self.settings.audio_output, self.controls.clone(), self.audio_tap.clone()) {
            Ok(session) => self.audio = Some(session),
            Err(error) => {
                self.audio_error = Some(error);
                self.audio_retry_at = Some(Instant::now() + AUDIO_RETRY);
            }
        }
    }

    /// Restarts the sound after a failure, once in a while.
    fn watch_audio(&mut self) {
        if let Some(failure) = self.audio.as_ref().and_then(Session::failure) {
            self.audio = None;
            self.audio_error = Some(failure);
            self.audio_retry_at = Some(Instant::now() + AUDIO_RETRY);
        }
        if self.audio.is_none() && self.audio_retry_at.is_some_and(|at| Instant::now() >= at) {
            self.refresh_audio_devices();
            self.start_audio();
        }
    }

    // --- Actions ---------------------------------------------------------------

    fn show_toast(&mut self, text: &str) {
        self.toast = Some((text.to_string(), Instant::now()));
    }

    fn toggle_interface(&mut self) {
        self.interface = !self.interface;
        self.settings.show_interface = self.interface;
        if !self.interface {
            self.show_toast(tr("Interfaz oculta · pulsa H para mostrarla", "Interface hidden · press H to show it"));
        } else {
            self.toast = None;
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        let fullscreen = !ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(fullscreen));
        self.settings.fullscreen = fullscreen;
    }

    fn toggle_mute(&mut self) {
        self.settings.muted = !self.settings.muted;
        self.controls.muted.store(self.settings.muted, Ordering::Relaxed);
        self.show_toast(if self.settings.muted { tr("Sonido silenciado", "Sound muted") } else { tr("Sonido activado", "Sound on") });
    }

    fn change_volume(&mut self, by: i32) {
        self.settings.volume = (self.settings.volume as i32 + by).clamp(0, 100) as u32;
        self.controls.volume.store(self.settings.volume, Ordering::Relaxed);
        self.show_toast(&trf("Volumen: {} %", "Volume: {}%", &[&self.settings.volume.to_string()]));
    }

    fn choose_device(&mut self, device: DeviceInfo) {
        if device.id == self.settings.device_id && device.name == self.settings.device_name {
            return;
        }
        self.stop_recording(false);
        self.settings.device_id = device.id;
        self.settings.device_name = device.name;
        // Another device: its best mode, and its own sound.
        self.settings.mode = None;
        self.start_capture();
        if self.settings.audio_input == AudioInput::Automatic {
            self.start_audio();
        }
    }

    fn choose_mode(&mut self, mode: Option<VideoMode>) {
        if mode == self.settings.mode {
            return;
        }
        self.stop_recording(false);
        self.settings.mode = mode;
        self.start_capture();
    }

    // --- Recording ---------------------------------------------------------------

    fn record_folder(&self) -> PathBuf {
        self.settings.record_folder.clone().unwrap_or_else(record::default_folder)
    }

    fn toggle_recording(&mut self) {
        if self.recorder.is_some() {
            self.stop_recording(false);
        } else {
            self.start_recording();
        }
    }

    fn start_recording(&mut self) {
        if self.recorder.is_some() || self.saving.is_some() {
            return;
        }
        let picture = self.slot.picture_size().filter(|_| self.live());
        let mode = self.capture.as_ref().and_then(|capture| capture.status().current);
        let (Some((width, height)), Some(mode)) = (picture, mode) else {
            self.show_toast(tr("No hay imagen que grabar: espera a que llegue la señal.", "Nothing to record: wait for the signal."));
            return;
        };
        let colorimetry = self.slot.colorimetry().unwrap_or(Colorimetry::guess(height));
        let video = VideoFormat { width, height, fps_num: mode.fps_num, fps_den: mode.fps_den.max(1), colorimetry };
        let plan = Plan {
            path: record::new_path(&self.record_folder()),
            video,
            audio: self.audio.is_some(),
            bitrate: self.settings.quality.bitrate(width, height, video.fps()),
        };
        match Recorder::start(plan) {
            Ok(recorder) => {
                self.slot.set_tap(Some(recorder.tap()));
                *self.audio_tap.lock().unwrap() = Some(recorder.tap());
                self.show_toast(&trf("Grabando con {}", "Recording with {}", &[&encoder_label(&recorder.encoder)]));
                self.recorder = Some(recorder);
            }
            Err(error) => self.show_toast(&trf("No se pudo grabar: {}", "Could not record: {}", &[&error])),
        }
    }

    /// Ends the recording. The file is finished on another thread, unless
    /// `wait` (SharkViewer is closing).
    fn stop_recording(&mut self, wait: bool) {
        let Some(recorder) = self.recorder.take() else { return };
        self.slot.set_tap(None);
        *self.audio_tap.lock().unwrap() = None;
        if wait {
            let _ = recorder.stop();
            return;
        }
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(recorder.stop());
        });
        self.saving = Some(receiver);
    }

    fn watch_recording(&mut self) {
        if self.recorder.as_ref().is_some_and(|recorder| recorder.failure().is_some()) {
            self.stop_recording(false);
        }
        let Some(receiver) = &self.saving else { return };
        let Ok(result) = receiver.try_recv() else { return };
        self.saving = None;
        match result {
            Ok(path) => {
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                self.show_toast(&trf("Grabación guardada: {}", "Recording saved: {}", &[&name]));
            }
            Err(error) => self.show_toast(&trf("La grabación falló: {}", "The recording failed: {}", &[&error])),
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.key_pressed(Key::R)) {
            self.toggle_recording();
        }
        let (toggle, fullscreen, leave, mute, up, down, help) = ctx.input(|input| {
            (
                input.key_pressed(Key::H),
                input.key_pressed(Key::F11) || (input.modifiers.alt && input.key_pressed(Key::Enter)),
                input.key_pressed(Key::Escape),
                input.key_pressed(Key::M),
                input.key_pressed(Key::ArrowUp),
                input.key_pressed(Key::ArrowDown),
                input.key_pressed(Key::F1),
            )
        });
        if toggle {
            self.toggle_interface();
        }
        if fullscreen {
            self.toggle_fullscreen(ctx);
        }
        if leave {
            if self.shortcuts_open {
                self.shortcuts_open = false;
            } else if ctx.input(|input| input.viewport().fullscreen.unwrap_or(false)) {
                self.toggle_fullscreen(ctx);
            }
        }
        if mute {
            self.toggle_mute();
        }
        if up {
            self.change_volume(5);
        }
        if down {
            self.change_volume(-5);
        }
        if help {
            self.shortcuts_open = !self.shortcuts_open;
        }
    }

    /// Remembers where the window is, while it is not fullscreen.
    fn track_window(&mut self, ctx: &egui::Context) {
        let (fullscreen, minimized, maximized, outer, inner) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.fullscreen.unwrap_or(false),
                viewport.minimized.unwrap_or(false),
                viewport.maximized.unwrap_or(false),
                viewport.outer_rect,
                viewport.inner_rect,
            )
        });
        if fullscreen || minimized || maximized {
            return;
        }
        if let (Some(outer), Some(inner)) = (outer, inner) {
            let place = WindowPlace { x: outer.min.x, y: outer.min.y, width: inner.width(), height: inner.height() };
            if place.width >= 100.0 && place.height >= 100.0 && self.settings.window != Some(place) {
                self.settings.window = Some(place);
            }
        }
    }

    fn save_when_quiet(&mut self) {
        if self.settings == self.saved {
            self.changed_at = None;
            return;
        }
        let changed_at = *self.changed_at.get_or_insert_with(Instant::now);
        if changed_at.elapsed() >= SAVE_DELAY {
            self.settings.save();
            self.saved = self.settings.clone();
            self.changed_at = None;
        }
    }

    /// Vertical sync on: "mailbox" with Direct3D 12 (each picture replaces the
    /// one waiting, no tearing), the ordinary wait otherwise. Off: right away.
    fn apply_vsync(&mut self, frame: &mut eframe::Frame) {
        if self.applied_vsync == Some(self.settings.vsync) {
            return;
        }
        let present_mode = match (self.settings.vsync, self.dx12) {
            (true, true) => wgpu::PresentMode::Mailbox,
            (true, false) => wgpu::PresentMode::AutoVsync,
            (false, _) => wgpu::PresentMode::AutoNoVsync,
        };
        frame.set_wgpu_surface_config(egui_wgpu::SurfaceConfig { present_mode, desired_maximum_frame_latency: Some(1) });
        self.applied_vsync = Some(self.settings.vsync);
    }

    // --- What is happening, in words -------------------------------------------

    fn live(&self) -> bool {
        self.slot.since_last().is_some_and(|since| since < SIGNAL_TIMEOUT)
    }

    /// The chip of the bar: its text and colour.
    fn state_chip(&self) -> (&'static str, Color32) {
        if self.live() {
            return (tr("En vivo", "Live"), theme::OK);
        }
        match self.capture.as_ref().map(|c| c.status().state) {
            None => (tr("Sin dispositivo", "No device"), theme::TEXTO_SECUNDARIO),
            Some(State::Opening) => (tr("Conectando", "Connecting"), theme::TEXTO_SECUNDARIO),
            Some(State::Running) => (tr("Sin señal", "No signal"), theme::AVISO),
            Some(State::Retrying(_)) => (tr("Sin conexión", "Disconnected"), theme::ERROR),
        }
    }

    /// What to say over the picture when there is none: a title and a detail.
    fn message(&self) -> Option<(String, String)> {
        if self.live() {
            return None;
        }
        let name = &self.settings.device_name;
        let Some(capture) = &self.capture else {
            return Some((
                tr("Elige tu capturadora", "Choose your capture device").into(),
                tr("Ábrela en los ajustes (botón de la derecha, arriba). Si no aparece, conéctala y pulsa «Buscar».", "Pick it in the settings (button at the top right). If it is not listed, plug it in and press “Search”.").into(),
            ));
        };
        Some(match capture.status().state {
            State::Opening => (trf("Conectando con {}…", "Connecting to {}…", &[name]), String::new()),
            State::Running => (
                tr("Sin señal", "No signal").into(),
                trf(
                    "{} está conectada pero no le llega imagen. ¿Está encendida la consola? Revisa el cable HDMI.",
                    "{} is connected but gets no picture. Is the console on? Check the HDMI cable.",
                    &[name],
                ),
            ),
            State::Retrying(error) => (
                trf("Esperando a {}", "Waiting for {}", &[name]),
                format!("{error}\n{}", tr("Se conectará sola en cuanto esté disponible.", "It will connect by itself as soon as it is available.")),
            ),
        })
    }

    // --- Drawing -------------------------------------------------------------

    fn video(&mut self, ui: &mut Ui, area: Rect) {
        let response = ui.interact(area, ui.scope_id().with("video"), egui::Sense::click());
        if response.double_clicked() {
            self.toggle_fullscreen(ui.ctx());
        }
        let Some((width, height)) = self.slot.picture_size() else { return };
        // As large as fits, keeping its shape.
        let scale = (area.width() / width as f32).min(area.height() / height as f32);
        let rect = Rect::from_center_size(area.center(), vec2(width as f32 * scale, height as f32 * scale));
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, VideoCallback { slot: self.slot.clone() }));
    }

    fn message_over_picture(&self, ui: &Ui, area: Rect) {
        let Some((title, detail)) = self.message() else { return };
        let painter = ui.painter();
        // Over a frozen last picture, darken it so the text reads.
        painter.rect_filled(area, 0.0, theme::VISOR_FONDO.gamma_multiply(0.85));
        let center = area.center();
        let logo = Rect::from_center_size(center - vec2(0.0, 64.0), vec2(56.0, 56.0));
        painter.image(self.logo.id(), logo, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        painter.text(center, Align2::CENTER_CENTER, title, theme::bold(theme::TAM_TITULO), theme::TEXTO);
        let wrap = (area.width() - 80.0).clamp(200.0, 520.0);
        let mut job = egui::text::LayoutJob::simple(detail, theme::body(theme::TAM_TEXTO), theme::TEXTO_SECUNDARIO, wrap);
        job.halign = Align::Center;
        let galley = painter.layout_job(job);
        painter.galley(pos2(center.x, center.y + 22.0), galley, theme::TEXTO_SECUNDARIO);
    }

    fn mode_text(&self) -> Option<String> {
        let mode = self.capture.as_ref()?.status().current?;
        let mut text = mode.label();
        if mode.subtype != Subtype::Nv12 {
            text = format!("{text} · {}", mode.subtype.code());
        }
        Some(text)
    }

    fn bar(&mut self, ui: &mut Ui, area: Rect) {
        let rect = Rect::from_min_size(area.min, vec2(area.width(), BAR_HEIGHT));
        ui.painter().rect_filled(rect, 0.0, theme::FONDO.gamma_multiply(0.94));
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::BORDE));
        let inner = rect.shrink2(vec2(theme::RADIO + 6.0, 8.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
        ui.spacing_mut().item_spacing.x = 10.0;

        ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(26.0, 26.0)));
        ui.label(RichText::new("SharkViewer").font(theme::bold(theme::TAM_TITULO)).color(theme::TEXTO));
        ui.add_space(6.0);
        let (chip, color) = self.state_chip();
        widgets::chip(&mut ui, chip, color);
        if let Some(recorder) = &self.recorder {
            let seconds = recorder.elapsed().as_secs();
            let time = if seconds >= 3600 {
                format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
            } else {
                format!("{:02}:{:02}", seconds / 60, seconds % 60)
            };
            widgets::chip(&mut ui, &format!("● REC {time}"), theme::ERROR);
        }
        if let Some(mode) = self.mode_text() {
            ui.label(RichText::new(mode).font(theme::body(theme::TAM_TEXTO)).color(theme::TEXTO_SECUNDARIO));
        }
        let fps = self.slot.fps();
        if fps > 0.0 {
            let text = trf("recibe {} fps", "receiving {} fps", &[&video::fps_label(fps.round())]);
            ui.label(RichText::new(text).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO_DESACTIVADO));
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::icon_button(ui, "ojoCerrado", "", tr("Ocultar la interfaz (H)", "Hide the interface (H)"), false).clicked() {
                self.toggle_interface();
            }
            if widgets::icon_button(ui, "ajustes", "", tr("Ajustes", "Settings"), self.panel_open).clicked() {
                self.panel_open = !self.panel_open;
                if self.panel_open {
                    self.refresh_devices();
                    self.refresh_audio_devices();
                }
            }
            if widgets::icon_button(ui, "teclado", "", tr("Atajos de teclado (F1)", "Keyboard shortcuts (F1)"), self.shortcuts_open).clicked() {
                self.shortcuts_open = !self.shortcuts_open;
            }
            let fullscreen = ui.input(|input| input.viewport().fullscreen.unwrap_or(false));
            let (icon, help) = if fullscreen {
                ("reducir", tr("Salir de pantalla completa (F11 o Esc)", "Leave fullscreen (F11 or Esc)"))
            } else {
                ("ajustar", tr("Pantalla completa (F11 o doble clic)", "Fullscreen (F11 or double click)"))
            };
            if widgets::icon_button(ui, icon, "", help, false).clicked() {
                self.toggle_fullscreen(ui.ctx());
            }
            let recording = self.recorder.is_some();
            let help = if recording { tr("Detener la grabación (R)", "Stop recording (R)") } else { tr("Grabar (R)", "Record (R)") };
            if widgets::record_button(ui, recording, help).clicked() {
                self.toggle_recording();
            }
            let (icon, help) = if self.settings.muted {
                ("silencio", tr("Activar el sonido (M)", "Unmute (M)"))
            } else {
                ("sonido", tr("Silenciar (M)", "Mute (M)"))
            };
            if widgets::icon_button(ui, icon, "", help, self.settings.muted).clicked() {
                self.toggle_mute();
            }
        });
    }

    fn panel(&mut self, ui: &mut Ui, area: Rect) {
        let top = area.top() + BAR_HEIGHT + theme::RADIO + 2.0;
        let rect = Rect::from_min_max(pos2(area.right() - PANEL_WIDTH - 8.0, top), pos2(area.right() - 8.0, area.bottom() - 8.0));
        let mut panel_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)).sense(egui::Sense::click()));
        egui::Frame::NONE
            .fill(theme::PANEL.gamma_multiply(0.97))
            .stroke(Stroke::new(1.0, theme::BORDE))
            .corner_radius(theme::RADIO)
            .inner_margin(egui::Margin::same(14))
            .show(&mut panel_ui, |ui| {
                ui.set_width(PANEL_WIDTH - 28.0);
                egui::ScrollArea::vertical().max_height(rect.height() - 28.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    self.panel_contents(ui);
                });
            });
    }

    fn panel_contents(&mut self, ui: &mut Ui) {
        // The panel's title, then its sections, as SharkCut's property panel.
        ui.label(RichText::new(tr("Ajustes", "Settings")).font(theme::bold(theme::TAM_TEXTO)).color(theme::TEXTO));
        widgets::section(ui, tr("Video", "Video"));

        // Device, with the button to look for new ones beside it.
        let mut names: Vec<String> = self.devices.iter().map(|d| d.name.clone()).collect();
        let mut selected = self.devices.iter().position(|d| d.id == self.settings.device_id || d.name == self.settings.device_name);
        if selected.is_none() && !self.settings.device_name.is_empty() {
            // Saved but not connected now: still shown, waiting for it.
            names.push(trf("{} (desconectada)", "{} (unplugged)", &[&self.settings.device_name]));
            selected = Some(names.len() - 1);
        }
        let mut search = false;
        ui.horizontal(|ui| {
            let width = ui.available_width() - 40.0;
            ui.allocate_ui(vec2(width, 54.0), |ui| {
                if let Some(index) = widgets::selector(ui, "dispositivo", tr("Dispositivo de video", "Video device"), &names, selected) {
                    if let Some(device) = self.devices.get(index).cloned() {
                        self.choose_device(device);
                    }
                }
            });
            ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
                search = widgets::icon_button(ui, "restablecer", "", tr("Buscar dispositivos", "Search for devices"), false).clicked();
            });
        });
        if search {
            self.refresh_devices();
            self.refresh_audio_devices();
        }

        // Mode: the best one, or one the user picks.
        let status = self.capture.as_ref().map(Capture::status);
        let modes = status.as_ref().map(|s| s.modes.clone()).unwrap_or_default();
        let current = status.as_ref().and_then(|s| s.current);
        let mut options = vec![match (self.settings.mode, current) {
            (None, Some(mode)) => trf("Automático ({})", "Automatic ({})", &[&mode.label()]),
            _ => tr("Automático (el mejor)", "Automatic (the best)").into(),
        }];
        options.extend(modes.iter().map(|mode| match mode.subtype {
            Subtype::Mjpg => format!("{} · {}", mode.label(), tr("comprimido", "compressed")),
            _ => mode.label(),
        }));
        let selected = match self.settings.mode {
            None => Some(0),
            Some(wanted) => modes.iter().position(|mode| mode.same_picture(&wanted)).map(|i| i + 1).or(Some(0)),
        };
        if let Some(index) = widgets::selector(ui, "formato", tr("Resolución y fps", "Resolution and fps"), &options, selected) {
            self.choose_mode(if index == 0 { None } else { modes.get(index - 1).copied() });
        }

        ui.add_space(4.0);
        widgets::section(ui, tr("Audio", "Audio"));
        let matched = audio::matching_input(&self.settings.device_name, &self.audio_inputs).cloned();
        let mut options = vec![
            match &matched {
                Some(name) => trf("Automático ({})", "Automatic ({})", &[name]),
                None => tr("Automático (el de la capturadora)", "Automatic (the capture device’s)").into(),
            },
            tr("Sin audio", "No audio").into(),
        ];
        options.extend(self.audio_inputs.iter().cloned());
        let selected = match &self.settings.audio_input {
            AudioInput::Automatic => Some(0),
            AudioInput::Off => Some(1),
            AudioInput::Named(name) => self.audio_inputs.iter().position(|n| n == name).map(|i| i + 2),
        };
        if let Some(index) = widgets::selector(ui, "entrada", tr("Entrada de audio", "Audio input"), &options, selected) {
            let choice = match index {
                0 => AudioInput::Automatic,
                1 => AudioInput::Off,
                i => AudioInput::Named(self.audio_inputs[i - 2].clone()),
            };
            if choice != self.settings.audio_input {
                self.settings.audio_input = choice;
                self.start_audio();
            }
        }

        let mut options = vec![
            tr("La de Windows", "Windows’ default").to_string(),
            tr("Sin monitoreo (no se oye aquí)", "No monitoring (not heard here)").to_string(),
        ];
        options.extend(self.audio_outputs.iter().cloned());
        let selected = match &self.settings.audio_output {
            AudioOutput::Default => Some(0),
            AudioOutput::Silent => Some(1),
            AudioOutput::Named(name) => self.audio_outputs.iter().position(|n| n == name).map(|i| i + 2),
        };
        if let Some(index) = widgets::selector(ui, "salida", tr("Salida de audio", "Audio output"), &options, selected) {
            let choice = match index {
                0 => AudioOutput::Default,
                1 => AudioOutput::Silent,
                i => AudioOutput::Named(self.audio_outputs[i - 2].clone()),
            };
            if choice != self.settings.audio_output {
                self.settings.audio_output = choice;
                self.start_audio();
            }
        }

        let mut volume = self.settings.volume as f32;
        let text = if self.settings.muted { tr("silenciado", "muted").to_string() } else { format!("{} %", self.settings.volume) };
        if widgets::slider(ui, tr("Volumen", "Volume"), &text, &mut volume, 0.0..=100.0).changed() {
            self.settings.volume = volume.round() as u32;
            self.controls.volume.store(self.settings.volume, Ordering::Relaxed);
        }
        if let Some(error) = &self.audio_error {
            ui.label(RichText::new(error).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::AVISO));
        }
        if let Some(session) = &self.audio {
            // What the sound is doing, to tell what is wrong if it sounds wrong.
            let format = |(rate, channels): (u32, u16)| trf("{} kHz · {} can.", "{} kHz · {} ch.", &[&video::fps_label(rate as f64 / 1000.0), &channels.to_string()]);
            let stats = session.stats();
            let text = match session.output_format {
                Some(output) => trf(
                    "{} → {} · retraso {} ms · cortes {}",
                    "{} → {} · delay {} ms · dropouts {}",
                    &[&format(session.input_format), &format(output), &format!("{:.0}", stats.delay_ms), &(stats.underruns + stats.overruns).to_string()],
                ),
                None => trf("{} · sin monitoreo", "{} · not monitored", &[&format(session.input_format)]),
            };
            ui.label(RichText::new(text).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO_DESACTIVADO));
        }

        self.recording_settings(ui);

        ui.add_space(4.0);
        widgets::section(ui, tr("Pantalla", "Display"));
        widgets::switch(ui, tr("Sincronización vertical", "Vertical sync"), &mut self.settings.vsync);
        ui.label(
            RichText::new(tr(
                "Sin ella, la imagen sale aún antes, pero puede verse algún corte horizontal.",
                "Without it the picture shows even sooner, but you may see some horizontal tearing.",
            ))
            .font(theme::body(theme::TAM_TEXTO_PEQUENO))
            .color(theme::TEXTO_SECUNDARIO),
        );
        let selected = Some(match self.settings.language {
            LanguageChoice::Auto => 0,
            LanguageChoice::Spanish => 1,
            LanguageChoice::English => 2,
        });
        if let Some(index) = widgets::selector(ui, "idioma", tr("Idioma", "Language"), &language_options(), selected) {
            self.settings.language = [LanguageChoice::Auto, LanguageChoice::Spanish, LanguageChoice::English][index];
            i18n::set_language(self.settings.language.language());
        }

        ui.add_space(4.0);
        self.about(ui);
    }

    /// "Acerca de", as in SharkTools: version, licence and trademark, who made it
    /// and where the code is. No Ko-fi here: that lives only on the download page.
    fn about(&mut self, ui: &mut Ui) {
        widgets::section(ui, tr("Acerca de", "About"));
        ui.label(RichText::new("SharkViewer").font(theme::bold(22.0)).color(theme::TEXTO));
        let version = trf("Versión {} · © 2026 KyoSumiVT", "Version {} · © 2026 KyoSumiVT", &[env!("CARGO_PKG_VERSION")]);
        ui.label(RichText::new(version).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO_SECUNDARIO));
        let small = |text: &str| RichText::new(text).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO_SECUNDARIO);
        ui.add(
            egui::Label::new(small(tr(
                "Software libre bajo la licencia GPL 3.0. El nombre, el logotipo y el icono son una marca de \
                 KyoSumiVT y no entran en la GPL. No recoge datos ni se conecta a internet: lo que capturas no sale \
                 de tu equipo.",
                "Free software under the GPL 3.0 licence. The name, the logo and the icon are a trademark of \
                 KyoSumiVT and are not covered by the GPL. It collects no data and does not connect to the internet: \
                 what you capture never leaves your computer.",
            )))
            .wrap(),
        );
        ui.label(RichText::new(tr("¿Quién es KyoSumi?", "Who is KyoSumi?")).font(theme::bold(theme::TAM_TEXTO)).color(theme::TEXTO));
        ui.add(
            egui::Label::new(small(tr(
                "Soy Kyo Sumi, VTuber (KyoSumiVT en Twitch, Kick, YouTube y TikTok) y creadora de SharkViewer y de \
                 SharkTools, una suite de apps pensadas para hacerle la vida más fácil a quien crea contenido. No soy \
                 desarrolladora: las ideo, las diseño y las pruebo, y están hechas con inteligencia artificial, con la \
                 ayuda de Zoe (Claude, de Anthropic). Puedes bajar cada app por separado o la suite completa. ¡Gracias \
                 por estar aquí!",
                "I am Kyo Sumi, a VTuber (KyoSumiVT on Twitch, Kick, YouTube and TikTok) and the creator of SharkViewer \
                 and SharkTools, a suite of apps made to make life easier for people who create content. I am not a \
                 developer: I come up with them, design them and test them, and they are made with artificial \
                 intelligence, with the help of Zoe (Claude, by Anthropic). You can get each app on its own or the \
                 whole suite. Thank you for being here!",
            )))
            .wrap(),
        );
        // Links open in the browser: SharkViewer itself never connects.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let open = |ui: &Ui, url: &str| ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            if widgets::text_button(ui, tr("Código en GitHub", "Code on GitHub"), theme::ACENTO).clicked() {
                open(ui, REPO);
            }
            if widgets::text_button(ui, tr("Reportar un error o proponer una idea", "Report a bug or suggest an idea"), theme::ACENTO).clicked() {
                open(ui, &format!("{REPO}/issues"));
            }
            // The libraries inside SharkViewer and their licences.
            if widgets::text_button(ui, tr("Licencias", "Licences"), theme::ACENTO).clicked() {
                open(ui, &format!("{REPO}/blob/main/licenses/LEEME.md"));
            }
        });
    }

    fn recording_settings(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        widgets::section(ui, tr("Grabación", "Recording"));
        let folder = self.record_folder();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            widgets::caption(ui, tr("Carpeta", "Folder"));
            ui.label(RichText::new(folder.display().to_string()).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO_SECUNDARIO));
        });
        ui.horizontal(|ui| {
            if widgets::icon_button(ui, "carpeta", tr("Abrir", "Open"), tr("Abrir la carpeta de las grabaciones", "Open the recordings folder"), false).clicked() {
                shell::open_folder(&folder);
            }
            if cfg!(windows) && widgets::button(ui, tr("Cambiar…", "Change…"), false, true).clicked() {
                if let Some(chosen) = shell::pick_folder(tr("Carpeta de las grabaciones", "Recordings folder"), &folder) {
                    self.settings.record_folder = (chosen != record::default_folder()).then_some(chosen);
                }
            }
        });

        // Quality, with what it means for the current picture.
        let current = self.capture.as_ref().and_then(|capture| capture.status().current);
        let (width, height, fps) = current.map_or((1920, 1080, 60.0), |mode| (mode.width, mode.height, mode.fps()));
        let qualities = [Quality::High, Quality::Medium, Quality::Light];
        let options: Vec<String> = qualities
            .iter()
            .map(|quality| {
                let name = match quality {
                    Quality::High => tr("Alta", "High"),
                    Quality::Medium => tr("Media", "Medium"),
                    Quality::Light => tr("Ligera", "Light"),
                };
                let megabits = (quality.bitrate(width, height, fps) as f64 / 1_000_000.0).round();
                let gigabytes = megabits / 8.0 * 3600.0 / 1000.0;
                trf("{} · {} Mbit/s (≈ {} GB por hora)", "{} · {} Mbit/s (≈ {} GB per hour)", &[name, &format!("{megabits:.0}"), &video::fps_label((gigabytes * 10.0).round() / 10.0)])
            })
            .collect();
        let selected = qualities.iter().position(|quality| *quality == self.settings.quality);
        if let Some(index) = widgets::selector(ui, "calidad", tr("Calidad", "Quality"), &options, selected) {
            self.settings.quality = qualities[index];
        }
        let note = match &self.recorder {
            Some(recorder) => trf(
                "Grabando con {} · fotogramas perdidos: {}",
                "Recording with {} · dropped frames: {}",
                &[&encoder_label(&recorder.encoder), &recorder.dropped().to_string()],
            ),
            None => tr(
                "Se graba en MKV (H.264 y AAC), con la tarjeta gráfica si puede. Si el equipo se apaga a mitad, lo grabado hasta entonces se conserva.",
                "Recorded as MKV (H.264 and AAC), on the graphics card when possible. If the computer stops midway, what was recorded until then is kept.",
            )
            .to_string(),
        };
        ui.label(RichText::new(note).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO_SECUNDARIO));
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        let rows = [
            ("H", tr("Mostrar u ocultar la interfaz", "Show or hide the interface")),
            ("F11", tr("Pantalla completa (también doble clic o Alt+Intro)", "Fullscreen (also double click or Alt+Enter)")),
            ("Esc", tr("Salir de pantalla completa", "Leave fullscreen")),
            ("R", tr("Grabar o detener la grabación", "Start or stop recording")),
            ("M", tr("Silenciar o activar el sonido", "Mute or unmute")),
            ("↑ ↓", tr("Subir o bajar el volumen", "Volume up or down")),
            ("F1", tr("Esta lista", "This list")),
        ];
        let modal = egui::Modal::new(egui::Id::unique("atajos"))
            .backdrop_color(theme::VELO)
            .frame(egui::Frame::NONE.fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDE)).corner_radius(theme::RADIO).inner_margin(egui::Margin::same(22)))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(tr("Atajos de teclado", "Keyboard shortcuts")).font(theme::bold(theme::TAM_TITULO)).color(theme::TEXTO));
                ui.add_space(8.0);
                egui::Grid::new("filas").num_columns(2).spacing(vec2(14.0, 10.0)).show(ui, |ui| {
                    for (key, what) in rows {
                        widgets::chip(ui, key, theme::ACENTO);
                        ui.label(RichText::new(what).font(theme::body(theme::TAM_TEXTO)).color(theme::TEXTO));
                        ui.end_row();
                    }
                });
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| widgets::button(ui, tr("Cerrar", "Close"), true, true).clicked()).inner
            });
        if modal.inner || modal.should_close() {
            self.shortcuts_open = false;
        }
    }

    fn toast(&mut self, ui: &Ui, area: Rect) {
        let Some((text, since)) = &self.toast else { return };
        let age = since.elapsed().as_secs_f32();
        if age > 3.0 {
            self.toast = None;
            return;
        }
        let fade = (3.0 - age).clamp(0.0, 0.5) * 2.0;
        let painter = ui.painter();
        let galley = painter.layout_no_wrap(text.clone(), theme::body(theme::TAM_TEXTO), theme::TEXTO.gamma_multiply(fade));
        let size = galley.size() + vec2(28.0, 16.0);
        let rect = Rect::from_center_size(pos2(area.center().x, area.bottom() - 48.0), size);
        painter.rect(rect, theme::RADIO, theme::PANEL_ELEVADO.gamma_multiply(0.95 * fade), Stroke::new(1.0, theme::BORDE.gamma_multiply(fade)), StrokeKind::Inside);
        painter.galley(rect.center() - galley.size() / 2.0, galley, theme::TEXTO.gamma_multiply(fade));
    }
}

impl eframe::App for ViewerApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if shell::take(&self.show_request) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        self.apply_vsync(frame);
        self.keyboard(ctx);
        self.watch_audio();
        self.watch_recording();
        self.track_window(ctx);
        self.save_when_quiet();

        let moved = ctx.input(|input| input.pointer.delta() != egui::Vec2::ZERO || input.pointer.any_down());
        if moved {
            self.pointer_moved_at = Instant::now();
        }
        // Timers (the toast, the pointer, the signal check) need a frame now
        // and then even without pictures arriving.
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, theme::VISOR_FONDO);
        self.video(ui, area);
        self.message_over_picture(ui, area);
        if self.interface {
            self.bar(ui, area);
            if self.panel_open {
                self.panel(ui, area);
            }
        } else if self.pointer_moved_at.elapsed() > POINTER_IDLE && !self.shortcuts_open {
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        self.toast(ui, area);
        self.shortcuts(ui.ctx());
    }

    fn on_exit(&mut self) {
        // A recording in progress is finished properly before closing.
        self.stop_recording(true);
        self.settings.save();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::VISOR_FONDO.to_normalized_gamma_f32()
    }
}

/// Where the recording is encoded, in general terms: no names of encoders or
/// of other people's software in the interface.
fn encoder_label(name: &str) -> String {
    if name.starts_with("lib") {
        tr("el procesador", "the processor").into()
    } else {
        tr("la tarjeta gráfica", "the graphics card").into()
    }
}
