#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod astryx;
mod backdrops;
mod icons;
mod iso;
mod kit;
#[cfg(test)]
mod regression_tests;
mod trophies;
mod updater;
mod view;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::{
    App as RuneApp, AppHandle, AppSpec, Image, ImageCache, TextEdit, WindowHandle, WindowOptions,
};

use crate::astryx::TableState;
use crate::trophies::Trophy;
use crate::updater::UpdateInfo;

const SOURCE_HINT: &str = "Select the decrypted Cars: Race-O-Rama (BLUS30319) ISO or an extracted PS3_GAME folder with EBOOT.elf, CARS3.prx and CARS3.P3R in USRDIR.";

const DEFAULT_PAD_MAP: [usize; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];
/// PS3 digital bit index (0..15) for each of the 15 DualShock/Xbox buttons in `DUALSHOCK_ART` order.
const PAD_BITS: [u8; 15] = [9, 8, 15, 14, 13, 3, 12, 10, 11, 1, 2, 4, 6, 7, 5];

const DEFAULT_KEY_MAP: [&str; 15] = [
    "W", "S", "Q", "E", "Space", "Enter", "H", "Left Ctrl", "R", "C", "V", "Up", "Down", "Left",
    "Right",
];

const KEY_CHOICES: &[(&str, u16)] = &[
    ("A", 0x41), ("B", 0x42), ("C", 0x43), ("D", 0x44), ("E", 0x45), ("F", 0x46), ("G", 0x47),
    ("H", 0x48), ("I", 0x49), ("J", 0x4A), ("K", 0x4B), ("L", 0x4C), ("M", 0x4D), ("N", 0x4E),
    ("O", 0x4F), ("P", 0x50), ("Q", 0x51), ("R", 0x52), ("S", 0x53), ("T", 0x54), ("U", 0x55),
    ("V", 0x56), ("W", 0x57), ("X", 0x58), ("Y", 0x59), ("Z", 0x5A),
    ("0", 0x30), ("1", 0x31), ("2", 0x32), ("3", 0x33), ("4", 0x34),
    ("5", 0x35), ("6", 0x36), ("7", 0x37), ("8", 0x38), ("9", 0x39),
    ("Up", 0x26), ("Down", 0x28), ("Left", 0x25), ("Right", 0x27),
    ("Space", 0x20), ("Left Shift", 0xA0), ("Right Shift", 0xA1),
    ("Left Ctrl", 0xA2), ("Right Ctrl", 0xA3), ("Left Alt", 0xA4),
    ("Enter", 0x0D), ("Esc", 0x1B), ("Tab", 0x09), ("Backspace", 0x08),
];

fn vk_of_key(name: &str) -> Option<u16> {
    KEY_CHOICES.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, vk)| *vk)
}

const SIZES: &[(&str, &str)] = &[
    ("1280x720", "1280 × 720 (720p)"),
    ("1600x900", "1600 × 900 (900p)"),
    ("1920x1080", "1920 × 1080 (1080p)"),
    ("2560x1080", "2560 × 1080 (21:9)"),
    ("2560x1440", "2560 × 1440 (1440p)"),
    ("3440x1440", "3440 × 1440 (21:9)"),
    ("3840x1600", "3840 × 1600 (21:9)"),
    ("3840x2160", "3840 × 2160 (4K)"),
    ("5120x1440", "5120 × 1440 (32:9)"),
];

const FOV_SCALES: &[(&str, &str)] = &[
    ("0.80", "80%"),
    ("0.90", "90%"),
    ("1.00", "100% (Default)"),
    ("1.10", "110%"),
    ("1.20", "120%"),
    ("1.30", "130%"),
];

const MODES: &[&str] = &["Windowed", "Borderless", "Fullscreen"];
const RATES: &[&str] = &["30 FPS", "60 FPS", "120 FPS", "Unlimited"];
const LANGUAGES: &[&str] = &["English", "French"];
const RENDER_SCALES: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("1", "1× (720p)"),
    ("1.5", "1.5× (1080p)"),
    ("2", "2× (1440p)"),
    ("2.5", "2.5× (1800p)"),
    ("3", "3× (2160p)"),
];
const ANISO_MODES: &[(&str, &str)] = &[
    ("-1", "Game Default"),
    ("0", "Bilinear"),
    ("4", "4× Anisotropic"),
    ("8", "8× Anisotropic"),
    ("16", "16× Anisotropic"),
];
const SLIDESHOW_INTERVALS: &[(&str, &str)] = &[
    ("0", "Off"),
    ("4", "4 Seconds"),
    ("8", "8 Seconds"),
    ("15", "15 Seconds"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Welcome,
    Garage,
    Settings,
    Controls,
    Saves,
    Trophies,
}

#[derive(Clone, PartialEq, Eq)]
struct SaveSlot {
    id: String,
    label: String,
    detail: String,
    root: PathBuf,
    builtin: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Graphics,
    Gameplay,
    System,
}

#[derive(Clone)]
struct Settings {
    game_dir: String,
    size: String,
    mode: String,
    rate: String,
    vsync: bool,
    render_scale: String,
    aniso: String,
    shadows: bool,
    high_lod: bool,
    depth_blur: bool,
    mipmaps: bool,
    perf_hud: bool,
    skip_intro: bool,
    fov: String,
    vibration: u32,
    volume: u32,
    gpu_id: String,
    monitor: String,
    language: String,
    kbm_input: bool,
    merge_port0: bool,
    slideshow_secs: String,
    save_slot: String,
    pad_map: [usize; 15],
    key_steer_left: String,
    key_steer_right: String,
    key_map: [String; 15],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_dir: String::new(),
            size: "1920x1080".to_owned(),
            mode: "Windowed".to_owned(),
            rate: "60 FPS".to_owned(),
            vsync: true,
            render_scale: "auto".to_owned(),
            aniso: "16".to_owned(),
            shadows: true,
            high_lod: true,
            depth_blur: true,
            mipmaps: true,
            perf_hud: true,
            skip_intro: true,
            fov: "1.00".to_owned(),
            vibration: 100,
            volume: 100,
            gpu_id: "auto".to_owned(),
            monitor: String::new(),
            language: "English".to_owned(),
            kbm_input: false,
            merge_port0: true,
            slideshow_secs: "4".to_owned(),
            save_slot: "default".to_owned(),
            pad_map: DEFAULT_PAD_MAP,
            key_steer_left: "A".to_owned(),
            key_steer_right: "D".to_owned(),
            key_map: std::array::from_fn(|i| DEFAULT_KEY_MAP[i].to_owned()),
        }
    }
}

impl Settings {
    fn load(path: &Path) -> Self {
        let mut s = Self::default();
        if let Ok(raw) = fs::read_to_string(path) {
            for line in raw.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    let k = k.trim();
                    let v = v.trim();
                    let as_bool = |val: &str| val != "0" && !val.eq_ignore_ascii_case("false");
                    match k {
                        "game_dir" => s.game_dir = v.to_owned(),
                        "size" => s.size = v.to_owned(),
                        "mode" => s.mode = v.to_owned(),
                        "rate" => s.rate = v.to_owned(),
                        "vsync" => s.vsync = as_bool(v),
                        "render_scale" => s.render_scale = v.to_owned(),
                        "aniso" => s.aniso = v.to_owned(),
                        "shadows" => s.shadows = as_bool(v),
                        "high_lod" => s.high_lod = as_bool(v),
                        "depth_blur" => s.depth_blur = as_bool(v),
                        "mipmaps" => s.mipmaps = as_bool(v),
                        "perf_hud" => s.perf_hud = as_bool(v),
                        "skip_intro" => s.skip_intro = as_bool(v),
                        "fov" => s.fov = v.to_owned(),
                        "vibration" => {
                            if let Ok(n) = v.parse::<u32>() {
                                s.vibration = n.min(100);
                            }
                        }
                        "volume" => {
                            if let Ok(n) = v.parse::<u32>() {
                                s.volume = n.min(200);
                            }
                        }
                        "gpu_id" => s.gpu_id = v.to_owned(),
                        "monitor" => s.monitor = v.to_owned(),
                        "language" => s.language = v.to_owned(),
                        "kbm_input" => s.kbm_input = as_bool(v),
                        "merge_port0" => s.merge_port0 = as_bool(v),
                        "slideshow_secs" => s.slideshow_secs = v.to_owned(),
                        "save_slot" => s.save_slot = v.to_owned(),
                        "pad_map" => {
                            let parsed: Option<Vec<usize>> = v.split(',')
                                .map(|part| part.trim().parse::<usize>().ok())
                                .collect();
                            if let Some(map) = parsed
                                && map.len() == DEFAULT_PAD_MAP.len()
                                && DEFAULT_PAD_MAP.iter().all(|key| map.contains(key))
                            {
                                s.pad_map.copy_from_slice(&map);
                            }
                        }
                        "key_steer_left" => {
                            if vk_of_key(v).is_some() {
                                s.key_steer_left = v.to_owned();
                            }
                        }
                        "key_steer_right" => {
                            if vk_of_key(v).is_some() {
                                s.key_steer_right = v.to_owned();
                            }
                        }
                        "key_map" => {
                            let parsed: Vec<String> = v
                                .split(',')
                                .map(|p| p.trim().to_owned())
                                .filter(|k| vk_of_key(k).is_some())
                                .collect();
                            if parsed.len() == 15 {
                                for (i, k) in parsed.into_iter().enumerate() {
                                    s.key_map[i] = k;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        s
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        let b = |v: bool| if v { 1 } else { 0 };
        let pad_map_str = self
            .pad_map
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let key_map_str = self.key_map.join(",");
        let body = format!(
            "game_dir={}\nsize={}\nmode={}\nrate={}\nvsync={}\nrender_scale={}\naniso={}\nshadows={}\nhigh_lod={}\ndepth_blur={}\nmipmaps={}\nperf_hud={}\nskip_intro={}\nfov={}\nvibration={}\nvolume={}\ngpu_id={}\nmonitor={}\nlanguage={}\nkbm_input={}\nmerge_port0={}\nslideshow_secs={}\nsave_slot={}\npad_map={}\nkey_steer_left={}\nkey_steer_right={}\nkey_map={}\n",
            self.game_dir,
            self.size,
            self.mode,
            self.rate,
            b(self.vsync),
            self.render_scale,
            self.aniso,
            b(self.shadows),
            b(self.high_lod),
            b(self.depth_blur),
            b(self.mipmaps),
            b(self.perf_hud),
            b(self.skip_intro),
            self.fov,
            self.vibration,
            self.volume,
            self.gpu_id,
            self.monitor,
            self.language,
            b(self.kbm_input),
            b(self.merge_port0),
            self.slideshow_secs,
            self.save_slot,
            pad_map_str,
            self.key_steer_left,
            self.key_steer_right,
            key_map_str,
        );
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        std::io::Write::write_all(&mut tmp, body.as_bytes())?;
        tmp.persist(path)?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct ToastNotice {
    pub id: u64,
    pub title: String,
    pub detail: Option<String>,
    pub error: bool,
}

struct App {
    handle: AppHandle<App>,
    assets: Option<view::Artwork>,
    cover: Option<Image>,
    backdrops: Vec<Image>,
    backdrop_index: usize,
    backdrop_seq: u64,
    backdrop_gen: u64,
    backdrop_timer_gen: u64,
    page: Page,
    settings_tab: SettingsTab,
    settings: Settings,
    settings_path: PathBuf,
    source_edit: TextEdit,
    menu: Option<String>,
    slots: Vec<SaveSlot>,
    trophies: Option<Result<Vec<Trophy>, String>>,
    trophies_source: String,
    unlocked_trophies: HashSet<u32>,
    trophy_table: TableState,
    toast: Option<ToastNotice>,
    toast_seq: u64,
    status: String,
    error: bool,
    child: Arc<Mutex<Option<Child>>>,
    playing: bool,
    preparing: bool,
    stopping: bool,
    /// The saved source's backdrops are loading: the welcome page shows a loader meanwhile.
    loading: bool,
    update_info: Option<Result<UpdateInfo, String>>,
    checking_update: bool,
    installing_update: bool,
    gpus: Vec<(String, String)>,
    monitors: Vec<(String, String)>,
}

impl App {
    fn open(handle: AppHandle<App>) -> Self {
        let settings_path = profile_dir().join("settings.ini");
        let mut settings = Settings::load(&settings_path);
        if settings.game_dir.is_empty()
            && let Some(found) = auto_detect_game_dir()
        {
            settings.game_dir = found.to_string_lossy().into_owned();
            let _ = settings.save(&settings_path);
        }
        // `RAMAPORT_SMOKE_PAGE=settings` opens that page for a headless `--snap`; `welcome`
        // shows the first-run page as if no game source were chosen (nothing is saved).
        let smoke_page = std::env::var("RAMAPORT_SMOKE_PAGE").ok();
        if smoke_page.as_deref() == Some("welcome") {
            settings.game_dir.clear();
        }
        let source_edit = TextEdit::new(&settings.game_dir);
        let ready = is_valid_source(Path::new(&settings.game_dir));
        let smoke = match smoke_page.as_deref() {
            Some("welcome") => Some(Page::Welcome),
            Some("garage") => Some(Page::Garage),
            Some("settings") => Some(Page::Settings),
            Some("controls") => Some(Page::Controls),
            Some("saves") => Some(Page::Saves),
            Some("trophies") => Some(Page::Trophies),
            _ => None,
        };
        // Like PistonPort: the welcome page loads a saved source, then opens the garage.
        let loading = ready && smoke.is_none();
        let page = smoke.unwrap_or(Page::Welcome);
        let settings_tab = match std::env::var("RAMAPORT_SMOKE_TAB").as_deref() {
            Ok("gameplay") => SettingsTab::Gameplay,
            Ok("system") => SettingsTab::System,
            _ => SettingsTab::Graphics,
        };
        let toast = std::env::var("RAMAPORT_SMOKE_TOAST").ok().filter(|v| !v.is_empty()).map(|raw| {
            let (title, detail) = match raw.split_once('|') {
                Some((t, d)) => (t.to_owned(), Some(d.to_owned())),
                None => (raw, None),
            };
            ToastNotice { id: 1, title, detail, error: true }
        });
        let slots = discover_save_slots();
        let unlocked_trophies = slots
            .iter()
            .find(|s| s.id == settings.save_slot)
            .map(|s| read_unlocked_trophies(&trophies_dir_for_slot(s)))
            .unwrap_or_default();
        Self {
            handle,
            assets: None,
            cover: None,
            backdrops: Vec::new(),
            backdrop_index: 0,
            backdrop_seq: 0,
            backdrop_gen: 0,
            backdrop_timer_gen: 0,
            page,
            settings_tab,
            settings,
            settings_path,
            source_edit,
            menu: None,
            slots,
            trophies: None,
            trophies_source: String::new(),
            unlocked_trophies,
            trophy_table: TableState::new().key("trophies"),
            toast,
            toast_seq: 1,
            status: if loading { "Loading Cars: Race-O-Rama…".to_owned() } else { "Ready to Play".to_owned() },
            error: false,
            child: Arc::new(Mutex::new(None)),
            playing: false,
            preparing: false,
            stopping: false,
            loading,
            update_info: None,
            checking_update: false,
            installing_update: false,
            gpus: Vec::new(),
            monitors: enumerate_monitors(),
        }
    }

    fn setup(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        let cache = Arc::new(ImageCache::new(wake));
        self.assets = Some(view::Artwork::load(cache));
        self.reload_artwork();
        if self.page == Page::Trophies {
            self.load_trophies();
        }
        if std::env::var_os("RAMAPORT_SMOKE_PAGE").is_none() {
            self.check_for_updates(false);
            let handle = self.handle.clone();
            thread::spawn(move || {
                let gpus = enumerate_gpus();
                handle.update(move |app, _| {
                    app.gpus = gpus;
                });
            });
        }
    }

    fn check_for_updates(&mut self, manual: bool) {
        if self.checking_update || self.installing_update {
            return;
        }
        self.checking_update = true;
        let handle = self.handle.clone();
        let current = env!("CARGO_PKG_VERSION").to_owned();
        thread::spawn(move || {
            let res = updater::check_update(&current);
            handle.update(move |app, _| {
                app.checking_update = false;
                if manual {
                    match &res {
                        Ok(info) if info.available => {
                            app.push_toast(
                                format!("Update Available: {}", info.tag),
                                Some(info.title.clone()),
                                false,
                            );
                        }
                        Ok(info) => {
                            app.push_toast(
                                "RamaPort is Up to Date",
                                Some(format!("Latest release: {}", info.tag)),
                                false,
                            );
                        }
                        Err(err) => {
                            app.push_toast("Update Check Unavailable", Some(err.clone()), true);
                        }
                    }
                } else if let Ok(info) = &res
                    && info.available
                {
                    app.push_toast(
                        format!("Update Available: {}", info.tag),
                        Some("Open Settings → Source & System to update.".to_owned()),
                        false,
                    );
                }
                app.update_info = Some(res);
            });
        });
    }

    fn install_update(&mut self, asset_url: String, fallback_url: String) {
        if self.installing_update || self.playing {
            return;
        }
        if asset_url.is_empty() {
            if let Err(err) = updater::open_release_url(&fallback_url) {
                self.push_toast("Could Not Open Release Page", Some(err), true);
            }
            return;
        }
        self.installing_update = true;
        let handle = self.handle.clone();
        thread::spawn(move || {
            let res = updater::install_update(&asset_url);
            handle.update(move |app, _| {
                match res {
                    Ok(()) => {
                        std::process::exit(0);
                    }
                    Err(err) => {
                        app.installing_update = false;
                        app.push_toast("Update Failed", Some(err), true);
                    }
                }
            });
        });
    }

    fn cache(&self) -> Option<Arc<ImageCache>> {
        self.assets.as_ref().map(|a| a.cache.clone())
    }

    /// Opens a page from the title bar.
    fn go(&mut self, page: Page) {
        self.page = page;
        self.menu = None;
        match page {
            Page::Saves => self.refresh_slots(),
            Page::Trophies => self.load_trophies(),
            _ => {}
        }
    }

    fn report(&mut self, message: impl Into<String>, error: bool) {
        let text = message.into();
        if error {
            self.push_toast("Operation Failed", Some(text), true);
            self.status = "Ready to Play".to_owned();
        } else {
            self.status = text;
        }
        self.error = false;
    }

    fn push_toast(&mut self, title: impl Into<String>, detail: Option<String>, error: bool) {
        self.toast_seq += 1;
        let id = self.toast_seq;
        self.toast = Some(ToastNotice { id, title: title.into(), detail, error });
        let secs = if error { 6 } else { 4 };
        let handle = self.handle.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(secs));
            handle.update(move |app, _| {
                if app.toast.as_ref().is_some_and(|t| t.id == id) {
                    app.toast = None;
                }
            });
        });
    }

    fn dirty(&mut self) {
        self.report("Unsaved Changes", false);
    }

    /// The game a valid source holds, shown beside the source field.
    fn source_identity(&self) -> Option<String> {
        let src = PathBuf::from(self.source_edit.text.trim());
        if is_iso_file(&src) && iso::is_valid_ps3_iso(&src) {
            Some("Cars: Race-O-Rama · BLUS30319 · ISO".to_owned())
        } else if is_valid_game_dir(&src) {
            Some("Cars: Race-O-Rama · BLUS30319 · Folder".to_owned())
        } else {
            None
        }
    }

    fn save_settings(&mut self) {
        let src = self.source_edit.text.trim();
        if !src.is_empty() && !is_valid_source(Path::new(src)) {
            self.push_toast("Invalid Game Source", Some(SOURCE_HINT.to_owned()), true);
            return;
        }
        self.persist_source(src.to_owned());
    }

    fn persist_source(&mut self, src: String) -> bool {
        let previous = std::mem::replace(&mut self.settings.game_dir, src);
        match self.settings.save(&self.settings_path) {
            Ok(()) => {
                self.reload_artwork();
                self.status = "Ready to Play".to_owned();
                self.push_toast("Settings Saved", None, false);
                true
            }
            Err(e) => {
                self.settings.game_dir = previous;
                self.push_toast("Could Not Save Settings", Some(e.to_string()), true);
                false
            }
        }
    }

    fn reset_settings(&mut self) {
        let dir = self.settings.game_dir.clone();
        let slot = self.settings.save_slot.clone();
        self.settings = Settings::default();
        self.settings.game_dir = dir;
        self.settings.save_slot = slot;
        let _ = self.settings.save(&self.settings_path);
        self.schedule_backdrop_timer();
        self.status = "Ready to Play".to_owned();
        self.push_toast("Defaults Restored", None, false);
    }

    fn remap_pad(&mut self, slot: usize, target: usize) {
        if slot >= 15 || target >= 15 {
            return;
        }
        let prev = self.settings.pad_map[slot];
        if prev == target {
            return;
        }
        if let Some(other) = self.settings.pad_map.iter().position(|&v| v == target) {
            self.settings.pad_map[other] = prev;
        }
        self.settings.pad_map[slot] = target;
        self.dirty();
    }

    fn remap_key(&mut self, slot: usize, chosen: &str) {
        if slot >= 15 || vk_of_key(chosen).is_none() {
            return;
        }
        let prev = self.settings.key_map[slot].clone();
        if prev == chosen {
            return;
        }
        if self.settings.key_steer_left == chosen {
            self.settings.key_steer_left = prev;
        } else if self.settings.key_steer_right == chosen {
            self.settings.key_steer_right = prev;
        } else if let Some(other) = self.settings.key_map.iter().position(|k| k == chosen) {
            self.settings.key_map[other] = prev;
        }
        self.settings.key_map[slot] = chosen.to_owned();
        self.dirty();
    }

    fn remap_steer_key(&mut self, right: bool, chosen: &str) {
        if vk_of_key(chosen).is_none() {
            return;
        }
        let prev = if right {
            self.settings.key_steer_right.clone()
        } else {
            self.settings.key_steer_left.clone()
        };
        if prev == chosen {
            return;
        }
        if right && self.settings.key_steer_left == chosen {
            self.settings.key_steer_left = prev;
        } else if !right && self.settings.key_steer_right == chosen {
            self.settings.key_steer_right = prev;
        } else if let Some(other) = self.settings.key_map.iter().position(|k| k == chosen) {
            self.settings.key_map[other] = prev;
        }
        if right {
            self.settings.key_steer_right = chosen.to_owned();
        } else {
            self.settings.key_steer_left = chosen.to_owned();
        }
        self.dirty();
    }

    fn reset_controls(&mut self) {
        self.settings.pad_map = DEFAULT_PAD_MAP;
        self.settings.key_steer_left = "A".to_owned();
        self.settings.key_steer_right = "D".to_owned();
        self.settings.key_map = std::array::from_fn(|i| DEFAULT_KEY_MAP[i].to_owned());
        let _ = self.settings.save(&self.settings_path);
        self.status = "Ready to Play".to_owned();
        self.push_toast("Controls Reset", None, false);
    }

    fn select_slot(&mut self, id: &str) {
        self.settings.save_slot = id.to_owned();
        let _ = self.settings.save(&self.settings_path);
        self.refresh_unlocked_trophies();
        let label = self.slots.iter().find(|s| s.id == id).map_or(id, |s| s.label.as_str());
        self.status = format!("Active Save: {label}");
        self.error = false;
    }

    fn refresh_unlocked_trophies(&mut self) {
        self.unlocked_trophies = self
            .slots
            .iter()
            .find(|s| s.id == self.settings.save_slot)
            .map(|s| read_unlocked_trophies(&trophies_dir_for_slot(s)))
            .unwrap_or_default();
    }

    fn open_log(&mut self) {
        let log = profile_dir().join("game.log");
        if log.is_file() {
            open_in_shell(&log);
        } else {
            open_in_shell(&profile_dir());
            self.push_toast("No Game Log Yet", Some("Opened the profile folder instead.".to_owned()), false);
        }
    }

    fn clear_shader_cache(&mut self) {
        if let Some(sc) = shadercache_dir() {
            let _ = fs::remove_dir_all(&sc);
            let _ = fs::create_dir_all(&sc);
            self.push_toast("Shader Cache Cleared", None, false);
        }
    }

    fn open_coffee(&mut self) {
        if let Err(error) = view::open_coffee_page() {
            self.push_toast("Could Not Open Browser", Some(error), true);
        }
    }

    /// A newly chosen source: the welcome page gives way to the garage once it's valid.
    fn source_chosen(&mut self, valid: bool) {
        if valid && self.page == Page::Welcome {
            self.page = Page::Garage;
        }
    }

    fn load_trophies(&mut self) {
        self.refresh_unlocked_trophies();
        let src = self.settings.game_dir.trim().to_owned();
        if src == self.trophies_source && matches!(self.trophies, Some(Ok(_))) {
            return;
        }
        self.trophies_source = src.clone();
        self.trophies = None;
        if src.is_empty() {
            self.trophies = Some(Err("Select a Cars: Race-O-Rama ISO or game folder first.".to_owned()));
            return;
        }
        let Some(cache) = self.cache() else {
            return;
        };
        let path = PathBuf::from(&src);
        let is_iso = is_iso_file(&path);
        let handle = self.handle.clone();
        thread::spawn(move || {
            let res = trophies::load_catalog(&path, is_iso, &cache);
            handle.update(move |app, _| {
                if app.trophies_source == src {
                    app.trophies = Some(res);
                }
            });
        });
    }

    fn refresh_slots(&mut self) {
        self.slots = discover_save_slots();
        if !self.slots.iter().any(|s| s.id == self.settings.save_slot) {
            self.settings.save_slot = "default".to_owned();
        }
        self.refresh_unlocked_trophies();
    }

    fn import_save_folder(&mut self) {
        let Some(dir) = rfd::FileDialog::new()
            .set_title("Select Decrypted PS3 Save Folder (containing 0_DATA.DAT)")
            .pick_folder()
        else {
            return;
        };
        let data_file = dir.join("0_DATA.DAT");
        let hdr_file = dir.join("0_HEADER.DAT");
        if !data_file.is_file() || !hdr_file.is_file() {
            self.push_toast("Invalid Save Folder", Some("The folder must contain 0_DATA.DAT and 0_HEADER.DAT.".to_owned()), true);
            return;
        }
        if let Ok(hdr) = fs::read(&hdr_file)
            && hdr.len() == 144
        {
            self.push_toast("Encrypted Save", Some("Decrypt the PS3 save with RPCS3 or Apollo first.".to_owned()), true);
            return;
        }
        let raw_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported Save")
            .to_owned();
        let slot_id = match import_save(&dir, &save_slots_dir(), &raw_name) {
            Ok(id) => id,
            Err(e) => {
                self.push_toast("Could Not Import Save", Some(e.to_string()), true);
                return;
            }
        };
        self.refresh_slots();
        self.settings.save_slot = slot_id;
        let _ = self.settings.save(&self.settings_path);
        self.push_toast("Save Imported", Some(raw_name), false);
    }

    fn export_save_slot(&mut self, slot: &SaveSlot) {
        let Some(dest) = rfd::FileDialog::new()
            .set_title(format!("Export '{}' to Folder", slot.label))
            .pick_folder()
        else {
            return;
        };
        let src_dir = slot.root.join("BLUS30319-0");
        if !src_dir.is_dir() {
            self.push_toast("Could Not Export Save", Some("This slot has no BLUS30319-0 save yet.".to_owned()), true);
            return;
        }
        let target = dest.join("BLUS30319-0");
        match export_save(&src_dir, &target) {
            Ok(()) => self.push_toast("Save Exported", Some(target.display().to_string()), false),
            Err(e) => self.push_toast("Could Not Export Save", Some(e.to_string()), true),
        }
    }

    fn reload_artwork(&mut self) {
        let Some(cache) = self.cache() else {
            return;
        };
        self.backdrop_gen += 1;
        self.backdrop_timer_gen += 1;
        self.backdrops.clear();
        self.backdrop_index = 0;

        let src = PathBuf::from(self.settings.game_dir.trim());
        let is_iso = is_iso_file(&src);
        let cover_bytes = if is_iso {
            iso::read_file(&src, "PS3_GAME/PIC1.PNG").ok()
        } else {
            let ps3_game = if src.join("PS3_GAME").is_dir() {
                src.join("PS3_GAME")
            } else {
                src.clone()
            };
            fs::read(ps3_game.join("PIC1.PNG")).ok()
        };
        self.cover = cover_bytes.map(|b| cache.load(b));

        if !src.as_os_str().is_empty() && (is_iso || src.is_dir()) {
            let load_gen = self.backdrop_gen;
            let handle = self.handle.clone();
            let cache_dir = backdrops_cache_dir();
            thread::spawn(move || {
                let raw_list = backdrops::load_all_backdrops(&src, is_iso, &cache_dir);
                let mut loaded = Vec::with_capacity(raw_list.len());
                for bytes in raw_list {
                    let img = cache.load(bytes);
                    if img.wait().is_ok() {
                        loaded.push(img);
                    }
                }
                handle.update(move |app, tx| {
                    if app.backdrop_gen != load_gen {
                        return;
                    }
                    if app.loading {
                        app.loading = false;
                        app.status = "Ready to Play".to_owned();
                        if app.page == Page::Welcome {
                            app.page = Page::Garage;
                        }
                    }
                    if loaded.is_empty() {
                        return;
                    }
                    app.backdrops = loaded;
                    let start = if std::env::var_os("RAMAPORT_SMOKE_PAGE").is_some() {
                        0
                    } else {
                        random_backdrop_index(app.backdrops.len())
                    };
                    app.backdrop_index = start;
                    app.cover = Some(app.backdrops[start].clone());
                    app.backdrop_seq += 1;
                    tx.animated();
                    if app.backdrops.len() > 1 {
                        app.schedule_backdrop_timer();
                    }
                });
            });
        } else if self.loading {
            self.loading = false;
            self.status = "Ready to Play".to_owned();
            self.source_chosen(true);
        }
    }

    fn schedule_backdrop_timer(&mut self) {
        self.backdrop_timer_gen += 1;
        let token = self.backdrop_timer_gen;
        let handle = self.handle.clone();
        let secs: u64 = std::env::var("RAMAPORT_BACKDROP_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .or_else(|| self.settings.slideshow_secs.parse().ok())
            .unwrap_or(4);
        if secs == 0 {
            return;
        }
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(secs));
            handle.update(move |app, tx| {
                if token != app.backdrop_timer_gen || app.backdrops.len() <= 1 {
                    return;
                }
                if app.page == Page::Garage && !app.playing && !app.preparing {
                    app.backdrop_index = (app.backdrop_index + 1) % app.backdrops.len();
                    app.cover = Some(app.backdrops[app.backdrop_index].clone());
                    app.backdrop_seq += 1;
                    tx.animated();
                }
                app.schedule_backdrop_timer();
            });
        });
    }

    fn pick_iso(&mut self) {
        if let Some(file) = rfd::FileDialog::new()
            .set_title("Select Cars: Race-O-Rama (BLUS30319) PS3 ISO")
            .add_filter("PS3 Disc Image (*.iso)", &["iso"])
            .pick_file()
        {
            self.choose_source(&file);
        }
    }

    fn pick_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Select Cars: Race-O-Rama (BLUS30319) Folder")
            .pick_folder()
        {
            self.choose_source(&dir);
        }
    }

    fn choose_source(&mut self, path: &Path) {
        if !is_valid_source(path) {
            self.push_toast("Invalid Game Source", Some(SOURCE_HINT.to_owned()), true);
            return;
        }
        self.source_edit = TextEdit::new(path.to_string_lossy().as_ref());
        if self.persist_source(path.to_string_lossy().into_owned()) {
            self.source_chosen(true);
        }
    }

    fn launch_game(&mut self) {
        if self.playing || self.preparing {
            return;
        }
        let src = PathBuf::from(self.source_edit.text.trim());
        if !is_valid_source(&src) {
            self.push_toast("Invalid Game Source", Some(SOURCE_HINT.to_owned()), true);
            return;
        }
        self.settings.game_dir = src.to_string_lossy().into_owned();
        let _ = self.settings.save(&self.settings_path);
        let Some(game_exe) = find_game_exe() else {
            self.report("RamaPortGame.exe was not found next to RamaPort.exe", true);
            return;
        };
        if is_iso_file(&src) {
            let cache_dir = iso_cache_dir();
            let cached_elf = cache_dir.join("EBOOT.elf");
            let cached_prx = cache_dir.join("CARS3.prx");
            if cached_elf.is_file() && cached_prx.is_file() {
                self.spawn_game(game_exe, cache_dir, cached_elf, Some(src));
                return;
            }
            self.preparing = true;
            self.error = false;
            self.status = "Preparing EBOOT.elf from ISO…".to_owned();
            let handle = self.handle.clone();
            let iso_clone = src.clone();
            thread::spawn(move || {
                let res = prepare_iso_eboot(&iso_clone, &cache_dir);
                handle.update(move |app, _| {
                    app.preparing = false;
                    match res {
                        Ok((vfs_root, eboot_elf)) => {
                            app.spawn_game(game_exe, vfs_root, eboot_elf, Some(iso_clone))
                        }
                        Err(err) => app.report(err, true),
                    }
                });
            });
            return;
        }
        let Some((vfs_root, eboot_elf)) = resolve_game_paths(&src) else {
            self.report(SOURCE_HINT, true);
            return;
        };
        self.spawn_game(game_exe, vfs_root, eboot_elf, None);
    }

    fn spawn_game(
        &mut self,
        game_exe: PathBuf,
        vfs_root: PathBuf,
        eboot_elf: PathBuf,
        iso_path: Option<PathBuf>,
    ) {
        let (w, h) = self
            .settings
            .size
            .split_once('x')
            .unwrap_or(("1920", "1080"));
        let fps = self
            .settings
            .rate
            .split_whitespace()
            .next()
            .unwrap_or("60");
        let mut cmd = Command::new(&game_exe);
        let log_path = profile_dir().join("game.log");
        let _ = fs::create_dir_all(profile_dir());
        if let Ok(log_file) = fs::File::create(&log_path)
            && let Ok(err_file) = log_file.try_clone()
        {
            cmd.stdout(std::process::Stdio::from(log_file))
                .stderr(std::process::Stdio::from(err_file));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            // Keep the write end of the pipe in the launcher. Windows closes
            // it on launcher exit, including exits that bypass Rust destructors.
            cmd.creation_flags(CREATE_NO_WINDOW)
                .stdin(std::process::Stdio::piped())
                .env("RAMAPORT_LAUNCHER_PIPE", "1");
        }
        cmd.arg(&eboot_elf)
            .env("PS3_VFS_ROOT", &vfs_root)
            .env("PS3_VERBOSE", "0")
            .env("PS3_TITLE", "Cars: Race-O-Rama")
            .env("PS3_CLEAN_TITLE", "1")
            .env("GCM_DEFAULT_CTX_REPOINT", "1")
            .env("GCM_FIFO_FRAGMENTS", "1")
            .env("VP_NOFIXPROJ", "1")
            .env("SPURS_APPEND_CHAIN", "1")
            .env("LOD_SKY_ONLY", "0")
            .env("LOD_DIST_SCALE", if self.settings.high_lod { "2.0" } else { "1" })
            .env("DEPTH_BLUR", if self.settings.depth_blur { "1" } else { "0" })
            .env("RAMAPORT_SKIP_INTRO", if self.settings.skip_intro { "1" } else { "0" })
            .env("CULL_VP_SCALE", "0")
            .env("GCM_REF_GAP_US", "10")
            .env("RAMAPORT_WIDTH", w)
            .env("RAMAPORT_HEIGHT", h)
            .env("RAMAPORT_MODE", &self.settings.mode)
            .env("RAMAPORT_FPS", fps)
            .env("RAMAPORT_VSYNC", if self.settings.vsync { "1" } else { "0" })
            .env("RAMAPORT_HUD", if self.settings.perf_hud { "1" } else { "0" })
            .env("RAMAPORT_FOV", &self.settings.fov)
            .env("RAMAPORT_VIBRATION", self.settings.vibration.to_string())
            .env("RAMAPORT_VOLUME", self.settings.volume.to_string())
            .env("TEX_ANISO", &self.settings.aniso)
            .env("SHADOWS", if self.settings.shadows { "1" } else { "0" })
            .env("TEX_MIPS", if self.settings.mipmaps { "1" } else { "0" })
            .env("PAD_KBM", if self.settings.kbm_input { "1" } else { "0" })
            .env("PAD_MERGE_PORT0", if self.settings.merge_port0 { "1" } else { "0" })
            .env("PS3_LANG", if self.settings.language.eq_ignore_ascii_case("French") { "2" } else { "1" })
            .env("RAMAPORT_LANG", &self.settings.language);
        if self.settings.render_scale != "auto" {
            cmd.env("RES_SCALE", &self.settings.render_scale);
        }
        if self.settings.gpu_id != "auto" && !self.settings.gpu_id.is_empty() {
            cmd.env("D3D12_ADAPTER", &self.settings.gpu_id);
        }
        if !self.settings.monitor.is_empty() {
            cmd.env("RAMAPORT_MONITOR", &self.settings.monitor);
        }
        if self.settings.pad_map != DEFAULT_PAD_MAP {
            let remap: Vec<String> = self
                .settings
                .pad_map
                .iter()
                .enumerate()
                .filter(|&(i, &phys)| i != phys)
                .map(|(i, &phys)| format!("{}:{}", PAD_BITS[i], PAD_BITS[phys]))
                .collect();
            if !remap.is_empty() {
                cmd.env("RAMAPORT_PAD_REMAP", remap.join(","));
            }
        }
        {
            let mut kmap = Vec::with_capacity(17);
            if let Some(vk) = vk_of_key(&self.settings.key_steer_left) {
                kmap.push(format!("sl:{vk}"));
            }
            if let Some(vk) = vk_of_key(&self.settings.key_steer_right) {
                kmap.push(format!("sr:{vk}"));
            }
            for (i, key) in self.settings.key_map.iter().enumerate() {
                if let Some(vk) = vk_of_key(key) {
                    kmap.push(format!("{}:{vk}", PAD_BITS[i]));
                }
            }
            if !kmap.is_empty() {
                cmd.env("RAMAPORT_KEY_REMAP", kmap.join(","));
            }
        }
        if let Some(slot) = self.slots.iter().find(|s| s.id == self.settings.save_slot)
            && slot.id != "default"
        {
            if slot.builtin
                && let Some(tpl) = builtin_save_template()
            {
                if !slot.root.join("BLUS30319-0").join("0_DATA.DAT").is_file() {
                    let _ = copy_save_dir(&tpl, &slot.root.join("BLUS30319-0"));
                }
                if !slot.root.join("NPWR00798.json").is_file()
                    && let Some(tpl_trophy) = tpl.parent().map(|p| p.join("NPWR00798.json"))
                    && tpl_trophy.is_file()
                {
                    let _ = fs::copy(&tpl_trophy, slot.root.join("NPWR00798.json"));
                }
            }
            let _ = fs::create_dir_all(&slot.root);
            cmd.env("SAVEDATA_ROOT", &slot.root);
            cmd.env("TROPHY_ROOT", &slot.root);
        }
        if let Some(iso) = &iso_path {
            cmd.env("PS3_ISO_PATH", iso);
        }
        if let Some(dir) = game_exe.parent() {
            cmd.current_dir(dir);
        }
        match cmd.spawn() {
            Ok(child) => {
                *self.child.lock().unwrap() = Some(child);
                self.playing = true;
                self.stopping = false;
                self.error = false;
                self.status = "Running Cars: Race-O-Rama…".to_owned();
                let child_slot = self.child.clone();
                let handle = self.handle.clone();
                thread::spawn(move || {
                    loop {
                        let done = {
                            let mut guard = child_slot.lock().unwrap();
                            if let Some(c) = guard.as_mut() {
                                match c.try_wait() {
                                    Ok(Some(st)) => {
                                        *guard = None;
                                        Some(Ok(st))
                                    }
                                    Ok(None) => None,
                                    Err(e) => {
                                        *guard = None;
                                        Some(Err(e))
                                    }
                                }
                            } else {
                                Some(Err(std::io::Error::other("stopped")))
                            }
                        };
                        if let Some(res) = done {
                            handle.update(move |app, _| {
                                let stopped = app.stopping;
                                app.playing = false;
                                app.stopping = false;
                                app.status = "Ready to Play".to_owned();
                                app.error = false;
                                app.refresh_unlocked_trophies();
                                if let Ok(st) = res
                                    && !st.success()
                                    && !stopped
                                {
                                    app.push_toast(
                                        "Game Exited With an Error",
                                        Some(format!("{st}. See game.log for details.")),
                                        true,
                                    );
                                }
                            });
                            break;
                        }
                        thread::sleep(std::time::Duration::from_millis(250));
                    }
                });
            }
            Err(err) => self.report(format!("Could not launch RamaPortGame.exe: {err}"), true),
        }
    }

    fn stop_game(&mut self) {
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            self.stopping = true;
            self.status = "Stopping…".to_owned();
            let _ = child.kill();
        }
    }
}

fn profile_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("RamaPort")
}

fn resolve_game_paths(base: &Path) -> Option<(PathBuf, PathBuf)> {
    let (root, game) = if base.join("PS3_GAME").is_dir() {
        (base, base.join("PS3_GAME"))
    } else if base.file_name()?.to_str()?.eq_ignore_ascii_case("PS3_GAME") {
        (base.parent()?, base.to_path_buf())
    } else {
        return None;
    };
    // Some extracted builds omit disc metadata. Check it whenever it is present.
    match fs::read(game.join("PARAM.SFO")) {
        Ok(sfo) if !iso::supported_title(&sfo) => return None,
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return None,
        _ => {}
    }
    let usrdir = game.join("USRDIR");
    ["EBOOT.elf", "CARS3.prx", "CARS3.P3R"].iter()
        .all(|name| fs::metadata(usrdir.join(name)).is_ok_and(|m| m.is_file() && m.len() > 0))
        .then(|| (root.to_owned(), usrdir.join("EBOOT.elf")))
}

fn is_iso_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("iso"))
}

fn is_valid_source(path: &Path) -> bool {
    if is_iso_file(path) {
        iso::is_valid_ps3_iso(path)
    } else {
        is_valid_game_dir(path)
    }
}

fn iso_cache_dir() -> PathBuf {
    profile_dir().join("iso_cache").join("BLUS30319")
}

fn backdrops_cache_dir() -> PathBuf {
    profile_dir().join("backdrops").join("BLUS30319")
}

fn random_backdrop_index(count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize ^ (d.as_secs() as usize).wrapping_mul(2654435761))
        .unwrap_or(0);
    nanos % count
}

// Development builds may live under dist/ or Cargo's target directory.
fn checkout_root(exe_dir: &Path) -> Option<&Path> {
    exe_dir.ancestors().find(|root| {
        root.join("launcher/ramaport/Cargo.toml").is_file()
            && root.join("ramaport-recomp/CMakeLists.txt").is_file()
    })
}

fn find_rpcs3_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    std::iter::once(dir.join("tools/rpcs3/rpcs3.exe"))
        .chain(checkout_root(dir).map(|root| root.join("out/tools/rpcs3/rpcs3.exe")))
        .find(|p| p.is_file())
}

fn decrypt_iso_binary(
    iso_path: &Path,
    iso_inner: &str,
    tmp_bin: &Path,
    out_file: &Path,
) -> Result<(), String> {
    if out_file.is_file() {
        return Ok(());
    }
    let bytes = iso::read_file(iso_path, iso_inner)
        .map_err(|e| format!("Failed to read {iso_inner} from ISO: {e}"))?;
    fs::write(tmp_bin, bytes).map_err(|e| format!("Failed to write {}: {e}", tmp_bin.display()))?;
    let Some(rpcs3) = find_rpcs3_exe() else {
        let _ = fs::remove_file(tmp_bin);
        return Err(format!("{iso_inner} needs decryption (rpcs3.exe not found)"));
    };
    let mut cmd = Command::new(&rpcs3);
    cmd.args(["--headless", "--decrypt"]).arg(tmp_bin);
    if let Some(wd) = rpcs3.parent() {
        cmd.current_dir(wd);
    }
    let st = cmd
        .status()
        .map_err(|e| format!("Failed to run rpcs3 --decrypt: {e}"))?;
    let _ = fs::remove_file(tmp_bin);
    if !st.success() || !out_file.is_file() {
        return Err(format!("Could not decrypt {iso_inner} from ISO"));
    }
    Ok(())
}

fn prepare_iso_eboot(iso_path: &Path, cache_dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    fs::create_dir_all(cache_dir).map_err(|e| format!("Failed to create cache dir: {e}"))?;
    let eboot_elf = cache_dir.join("EBOOT.elf");
    let cars3_prx = cache_dir.join("CARS3.prx");
    decrypt_iso_binary(
        iso_path,
        "PS3_GAME/USRDIR/EBOOT.BIN",
        &cache_dir.join("EBOOT.BIN"),
        &eboot_elf,
    )?;
    decrypt_iso_binary(
        iso_path,
        "PS3_GAME/USRDIR/CARS3.SPRX",
        &cache_dir.join("CARS3.SPRX"),
        &cars3_prx,
    )?;
    Ok((cache_dir.to_path_buf(), eboot_elf))
}

fn is_valid_game_dir(base: &Path) -> bool {
    resolve_game_paths(base).is_some()
}

fn auto_detect_game_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    std::iter::once(dir.join("game"))
        .chain(checkout_root(dir).map(|root| root.join("out/game")))
        .find(|p| is_valid_game_dir(p))
}

fn find_game_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("RamaPort.Runtime/RamaPortGame.exe"),
        dir.join("RamaPort.Runtime/bin/RamaPortGame.exe"),
        dir.join("RamaPortGame.exe"),
    ].into_iter()
        .chain(checkout_root(dir).map(|root| root.join("ramaport-recomp/build/RamaPortGame.exe")))
        .find(|p| p.is_file())
}

fn open_in_shell(path: &Path) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

fn savedata_dir() -> PathBuf {
    if let Some(exe) = find_game_exe()
        && let Some(dir) = exe.parent()
    {
        let d = dir.join("gamedata").join("dev_hdd0").join("home").join("00000001").join("savedata");
        if d.is_dir() {
            return d;
        }
        return dir.join("gamedata");
    }
    profile_dir()
}

fn shadercache_dir() -> Option<PathBuf> {
    find_game_exe()?.parent().map(|d| d.join("shadercache"))
}

fn save_slots_dir() -> PathBuf {
    profile_dir().join("save-slots")
}

fn sanitize_slot_id(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if out.is_empty() || out.eq_ignore_ascii_case("default") || out.eq_ignore_ascii_case("builtin_100") {
        out = "imported".to_owned();
    }
    out
}

fn read_sfo_summary(save_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(save_dir.join("PARAM.SFO")).ok()?;
    let mut sub = String::new();
    let mut detail = String::new();
    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("SUB_TITLE=") {
            sub = v.trim().to_owned();
        } else if let Some(v) = line.strip_prefix("DETAIL=") {
            detail = v.trim().to_owned();
        }
    }
    if !sub.is_empty() && !detail.is_empty() {
        Some(format!("{sub} · {detail}"))
    } else if !sub.is_empty() {
        Some(sub)
    } else if !detail.is_empty() {
        Some(detail)
    } else {
        None
    }
}

fn trophies_dir_for_slot(slot: &SaveSlot) -> PathBuf {
    if slot.id == "default" {
        if let Some(exe) = find_game_exe()
            && let Some(dir) = exe.parent()
        {
            return dir.join("gamedata").join("trophies");
        }
        return profile_dir().join("trophies");
    }
    slot.root.clone()
}

fn read_unlocked_trophies(dir: &Path) -> HashSet<u32> {
    let mut out = HashSet::new();
    let Ok(raw) = fs::read_to_string(dir.join("NPWR00798.json")) else {
        return out;
    };
    for line in raw.lines() {
        if let Some(pos) = line.find("\"id\":") {
            let rest = line[pos + 5..].trim_start();
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(id) = digits.parse::<u32>() {
                out.insert(id);
            }
        }
    }
    out
}

fn builtin_save_template() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(exe) = find_game_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("saves").join("builtin_100").join("BLUS30319-0"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(
            dir.join("RamaPort.Runtime")
                .join("saves")
                .join("builtin_100")
                .join("BLUS30319-0"),
        );
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(root) = exe.parent().and_then(checkout_root)
    {
        candidates.push(root.join("dist/RamaPort/RamaPort.Runtime/saves/builtin_100/BLUS30319-0"));
    }
    candidates
        .into_iter()
        .find(|p| p.join("0_DATA.DAT").is_file() && p.join("0_HEADER.DAT").is_file())
}

fn discover_save_slots() -> Vec<SaveSlot> {
    let default_root = savedata_dir();
    let mut slots = vec![SaveSlot {
        id: "default".to_owned(),
        label: "Default Save".to_owned(),
        detail: "Start or continue your own game.".to_owned(),
        root: default_root,
        builtin: false,
    }];

    if let Some(tpl) = builtin_save_template() {
        let root = save_slots_dir().join("builtin_100");
        let save_dir = root.join("BLUS30319-0");
        if !save_dir.join("0_DATA.DAT").is_file() {
            let _ = copy_save_dir(&tpl, &save_dir);
        }
        if !root.join("NPWR00798.json").is_file()
            && let Some(tpl_trophy) = tpl.parent().map(|p| p.join("NPWR00798.json"))
            && tpl_trophy.is_file()
        {
            let _ = fs::create_dir_all(&root);
            let _ = fs::copy(&tpl_trophy, root.join("NPWR00798.json"));
        }
        slots.push(SaveSlot {
            id: "builtin_100".to_owned(),
            label: "100% Complete Save".to_owned(),
            detail: "100% Complete · 680,550 Bonus Points · All Events & Cars Unlocked".to_owned(),
            root,
            builtin: true,
        });
    }

    if let Ok(entries) = fs::read_dir(save_slots_dir()) {
        let mut extras: Vec<SaveSlot> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !p.is_dir() {
                    return None;
                }
                let id = e.file_name().to_string_lossy().into_owned();
                if id.starts_with('.') || id.eq_ignore_ascii_case("builtin_100") {
                    return None;
                }
                let detail = read_sfo_summary(&p.join("BLUS30319-0"))
                    .unwrap_or_else(|| "Imported save slot.".to_owned());
                Some(SaveSlot {
                    label: id.replace('_', " "),
                    id,
                    detail,
                    root: p,
                    builtin: false,
                })
            })
            .collect();
        extras.sort_by(|a, b| a.label.cmp(&b.label));
        slots.extend(extras);
    }
    slots
}

fn import_save(src: &Path, slots: &Path, name: &str) -> std::io::Result<String> {
    fs::create_dir_all(slots)?;
    let staging = tempfile::tempdir_in(slots)?;
    copy_save_dir(src, &staging.path().join("BLUS30319-0"))?;
    let base = sanitize_slot_id(name);
    for n in 1u64.. {
        let id = if n == 1 { base.clone() } else { format!("{base}_{n}") };
        let target = slots.join(&id);
        if target.try_exists()? {
            continue;
        }
        match fs::rename(staging.path(), &target) {
            Ok(()) => return Ok(id),
            Err(_) if target.try_exists()? => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("No free save slot"))
}

fn export_save(src: &Path, target: &Path) -> std::io::Result<()> {
    if target.try_exists()? {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists,
            "The selected folder already contains BLUS30319-0. Choose a different folder."));
    }
    let parent = target.parent().ok_or_else(|| std::io::Error::other("Missing export folder"))?;
    let staging = tempfile::tempdir_in(parent)?;
    copy_save_dir(src, staging.path())?;
    fs::rename(staging.path(), target)
}

fn copy_save_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for name in ["0_DATA.DAT", "0_HEADER.DAT"] {
        fs::copy(src.join(name), dst.join(name))?;
    }
    for name in ["ICON0.PNG", "PARAM.SFO"] {
        let s = src.join(name);
        if s.is_file() {
            fs::copy(&s, dst.join(name))?;
        }
    }
    fs::write(dst.join("PARAM.PFD"), "0_HEADER.DAT\n0_DATA.DAT\n")?;
    if !dst.join("PARAM.SFO").is_file() {
        fs::write(
            dst.join("PARAM.SFO"),
            "TITLE=Cars: Race-O-Rama\nSUB_TITLE=Cars: Race-O-Rama\nDETAIL=IMPORTED SAVE\nATTRIBUTE=0\nLIST_PARAM=USRPROF\n",
        )?;
    }
    Ok(())
}

fn enumerate_monitors() -> Vec<(String, String)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{LPARAM, RECT},
            Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
        };
        unsafe extern "system" fn cb(
            hmon: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            data: LPARAM,
        ) -> i32 {
            let out = unsafe { &mut *(data as *mut Vec<(String, String)>) };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..MONITORINFO::default()
            };
            if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
                let idx = out.len() + 1;
                let w = mi.rcMonitor.right - mi.rcMonitor.left;
                let h = mi.rcMonitor.bottom - mi.rcMonitor.top;
                out.push((idx.to_string(), format!("Display {idx} ({w}×{h})")));
            }
            1
        }
        let mut out: Vec<(String, String)> = Vec::new();
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(cb),
                (&raw mut out) as LPARAM,
            );
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

fn enumerate_gpus() -> Vec<(String, String)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_VideoController | Where-Object { $_.Name -and $_.Name -notmatch 'Basic Render|Parsec|Virtual' } | Select-Object -ExpandProperty Name)",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let Ok(out) = out else {
            return Vec::new();
        };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .enumerate()
            .map(|(i, name)| (i.to_string(), name.to_owned()))
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn center_window(window: &WindowHandle) {
    use rune::raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
        },
    };

    let _ = window.with_raw_handle(|handle| {
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as _;
        let mut frame = RECT::default();
        let mut display = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        unsafe {
            #[link(name = "dwmapi")]
            unsafe extern "system" {
                fn DwmSetWindowAttribute(
                    hwnd: *mut std::ffi::c_void,
                    dw_attribute: u32,
                    pv_attribute: *const std::ffi::c_void,
                    cb_attribute: u32,
                ) -> i32;
            }
            const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
            const DWMWCP_ROUND: u32 = 2;
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const pref).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if GetWindowRect(hwnd, &mut frame) == 0 || GetMonitorInfoW(monitor, &mut display) == 0 {
                return;
            }
            let area = display.rcWork;
            let x = area.left + ((area.right - area.left) - (frame.right - frame.left)) / 2;
            let y = area.top + ((area.bottom - area.top) - (frame.bottom - frame.top)) / 2;
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    });
}

/// Opens a web page in the default browser.
fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let result = Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let result = Command::new("xdg-open").arg(url).spawn();
    result.map(|_| ()).map_err(|e| e.to_string())
}

fn main() {
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    let spec = AppSpec {
        setup: Some(App::setup),
        min_size: Some((860.0, 525.0)),
        ..AppSpec::new(
            "RamaPort",
            (1024.0, 600.0),
            || unreachable!("initialized via init()"),
            view::view,
        )
    };
    let app = RuneApp::new(spec).on_window(move |window| {
        #[cfg(windows)]
        center_window(window);
        #[cfg(not(windows))]
        let _ = window;
    });
    // Like PistonPort: scroll bars always show, unless the command line says otherwise.
    let mut rune_args: Vec<String> = std::env::args().skip(1).collect();
    if !rune_args.iter().any(|arg| arg == "--scroll-bars") {
        rune_args.push("--scroll-bars".into());
        rune_args.push("always".into());
    }
    let handle = app.handle();
    app.args(rune_args)
        .init(move || App::open(handle))
        .window_options(WindowOptions {
            borderless: true,
            ..WindowOptions::default()
        })
        .run();
}
