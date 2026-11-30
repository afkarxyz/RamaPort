#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod astryx;
mod backdrops;
mod icons;
mod iso;
mod kit;
mod trophies;

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::{
    Align, App as RuneApp, AppHandle, AppSpec, Cx, El, Image, ImageCache, Spring, SpringPair,
    SurfaceFit, TextEdit, Transition, WindowHandle, WindowOptions, col, el, row, text,
};

use crate::astryx::{Cell, Kit, Tab, Table, TableColumn, TableState, TableStyle, WindowButtons};
use crate::kit::{self as ui, Placement};
use crate::trophies::Trophy;

const SIZES: &[(&str, &str)] = &[
    ("1280x720", "1280 × 720 (720p)"),
    ("1600x900", "1600 × 900 (900p)"),
    ("1920x1080", "1920 × 1080 (1080p)"),
    ("2560x1440", "2560 × 1440 (1440p)"),
    ("3840x2160", "3840 × 2160 (4K)"),
];

const MODES: &[&str] = &["Windowed", "Borderless", "Fullscreen"];
const RATES: &[&str] = &["30 FPS", "60 FPS", "120 FPS", "Unlimited"];
const LANGUAGES: &[&str] = &["English", "French"];
const RENDER_SCALES: &[(&str, &str)] = &[
    ("auto", "Auto (Match Display)"),
    ("1", "720p (1× Native)"),
    ("1.5", "1080p (1.5×)"),
    ("2", "1440p (2×)"),
    ("2.5", "1800p (2.5×)"),
    ("3", "2160p (3× 4K)"),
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
    mipmaps: bool,
    perf_hud: bool,
    language: String,
    kbm_input: bool,
    merge_port0: bool,
    slideshow_secs: String,
    save_slot: String,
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
            mipmaps: true,
            perf_hud: true,
            language: "English".to_owned(),
            kbm_input: false,
            merge_port0: true,
            slideshow_secs: "4".to_owned(),
            save_slot: "default".to_owned(),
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
                        "mipmaps" => s.mipmaps = as_bool(v),
                        "perf_hud" => s.perf_hud = as_bool(v),
                        "language" => s.language = v.to_owned(),
                        "kbm_input" => s.kbm_input = as_bool(v),
                        "merge_port0" => s.merge_port0 = as_bool(v),
                        "slideshow_secs" => s.slideshow_secs = v.to_owned(),
                        "save_slot" => s.save_slot = v.to_owned(),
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
        let body = format!(
            "game_dir={}\nsize={}\nmode={}\nrate={}\nvsync={}\nrender_scale={}\naniso={}\nshadows={}\nmipmaps={}\nperf_hud={}\nlanguage={}\nkbm_input={}\nmerge_port0={}\nslideshow_secs={}\nsave_slot={}\n",
            self.game_dir,
            self.size,
            self.mode,
            self.rate,
            b(self.vsync),
            self.render_scale,
            self.aniso,
            b(self.shadows),
            b(self.mipmaps),
            b(self.perf_hud),
            self.language,
            b(self.kbm_input),
            b(self.merge_port0),
            self.slideshow_secs,
            self.save_slot,
        );
        fs::write(path, body)
    }
}

struct App {
    handle: AppHandle<App>,
    window: Rc<RefCell<Option<WindowHandle>>>,
    cache: Option<Arc<ImageCache>>,
    icon: Option<Image>,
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
    open_select: Option<String>,
    slots: Vec<SaveSlot>,
    trophies: Option<Result<Vec<Trophy>, String>>,
    trophies_source: String,
    unlocked_trophies: HashSet<u32>,
    trophy_table: TableState,
    controls_table: TableState,
    status: String,
    error: bool,
    child: Arc<Mutex<Option<Child>>>,
    playing: bool,
    preparing: bool,
    stopping: bool,
}

impl App {
    fn open(handle: AppHandle<App>, window: Rc<RefCell<Option<WindowHandle>>>) -> Self {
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
        let page = match smoke_page.as_deref() {
            Some("settings") => Page::Settings,
            Some("controls") => Page::Controls,
            Some("saves") => Page::Saves,
            Some("trophies") => Page::Trophies,
            _ => Page::Garage,
        };
        let slots = discover_save_slots();
        Self {
            handle,
            window,
            cache: None,
            icon: None,
            cover: None,
            backdrops: Vec::new(),
            backdrop_index: 0,
            backdrop_seq: 0,
            backdrop_gen: 0,
            backdrop_timer_gen: 0,
            page,
            settings_tab: SettingsTab::Graphics,
            settings,
            settings_path,
            source_edit,
            open_select: None,
            slots,
            trophies: None,
            trophies_source: String::new(),
            unlocked_trophies: HashSet::new(),
            trophy_table: TableState::default(),
            controls_table: TableState::default(),
            status: if ready {
                "Ready to Play".to_owned()
            } else {
                "Select Cars: Race-O-Rama (BLUS30319) ISO or game folder".to_owned()
            },
            error: false,
            child: Arc::new(Mutex::new(None)),
            playing: false,
            preparing: false,
            stopping: false,
        }
    }

    fn setup(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        let cache = Arc::new(ImageCache::new(wake));
        self.icon = Some(cache.load(include_bytes!("../../../assets/ramaport-launcher.png").as_slice()));
        self.cache = Some(cache);
        self.reload_artwork();
        if self.page == Page::Trophies {
            self.load_trophies();
        }
    }

    fn load_trophies(&mut self) {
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
        let Some(cache) = self.cache.clone() else {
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
            self.status = "Folder must contain 0_DATA.DAT and 0_HEADER.DAT".to_owned();
            self.error = true;
            return;
        }
        if let Ok(hdr) = fs::read(&hdr_file)
            && hdr.len() == 144
        {
            self.status = "Save is PS3 PFD-encrypted (decrypt via RPCS3/Apollo first)".to_owned();
            self.error = true;
            return;
        }
        let raw_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported Save")
            .to_owned();
        let slot_id = sanitize_slot_id(&raw_name);
        let dest_root = save_slots_dir().join(&slot_id);
        let dest_dir = dest_root.join("BLUS30319-0");
        if let Err(e) = copy_save_dir(&dir, &dest_dir) {
            self.status = format!("Import failed: {e}");
            self.error = true;
            return;
        }
        self.refresh_slots();
        self.settings.save_slot = slot_id;
        let _ = self.settings.save(&self.settings_path);
        self.status = format!("Imported save '{raw_name}'");
        self.error = false;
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
            self.status = "Selected slot has no BLUS30319-0 save yet".to_owned();
            self.error = true;
            return;
        }
        let target = dest.join("BLUS30319-0");
        match copy_save_dir(&src_dir, &target) {
            Ok(()) => {
                self.status = format!("Exported save to {}", target.display());
                self.error = false;
            }
            Err(e) => {
                self.status = format!("Export failed: {e}");
                self.error = true;
            }
        }
    }

    fn reload_artwork(&mut self) {
        let Some(cache) = self.cache.clone() else {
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
                    if app.backdrop_gen != load_gen || loaded.is_empty() {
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
            let s = file.to_string_lossy().into_owned();
            self.settings.game_dir = s.clone();
            self.source_edit = TextEdit::new(&s);
            let _ = self.settings.save(&self.settings_path);
            self.reload_artwork();
            if iso::is_valid_ps3_iso(&file) {
                self.status = "Ready to Play (ISO)".to_owned();
                self.error = false;
            } else {
                self.status = "Selected ISO is not a decrypted PS3 disc image".to_owned();
                self.error = true;
            }
        }
    }

    fn pick_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Select Cars: Race-O-Rama (BLUS30319) Folder")
            .pick_folder()
        {
            let s = dir.to_string_lossy().into_owned();
            self.settings.game_dir = s.clone();
            self.source_edit = TextEdit::new(&s);
            let _ = self.settings.save(&self.settings_path);
            self.reload_artwork();
            if is_valid_game_dir(&dir) {
                self.status = "Ready to Play".to_owned();
                self.error = false;
            } else {
                self.status =
                    "Selected folder does not contain PS3_GAME/USRDIR/EBOOT.elf".to_owned();
                self.error = true;
            }
        }
    }

    fn launch_game(&mut self) {
        if self.playing || self.preparing {
            return;
        }
        self.settings.game_dir = self.source_edit.text.trim().to_owned();
        let _ = self.settings.save(&self.settings_path);
        let src = PathBuf::from(&self.settings.game_dir);
        let Some(game_exe) = find_game_exe() else {
            self.status = "RamaPortGame.exe not found next to RamaPort.exe".to_owned();
            self.error = true;
            return;
        };
        if is_iso_file(&src) {
            if !iso::is_valid_ps3_iso(&src) {
                self.status = "Selected ISO is not a decrypted PS3 disc image".to_owned();
                self.error = true;
                return;
            }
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
                        Err(err) => {
                            app.status = err;
                            app.error = true;
                        }
                    }
                });
            });
            return;
        }
        let Some((vfs_root, eboot_elf)) = resolve_game_paths(&src) else {
            self.status =
                "Select a PS3 ISO or folder containing PS3_GAME/USRDIR/EBOOT.elf".to_owned();
            self.error = true;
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
            .env("LOD_DIST_SCALE", "1")
            .env("CULL_VP_SCALE", "0")
            .env("GCM_REF_GAP_US", "10")
            .env("RAMAPORT_WIDTH", w)
            .env("RAMAPORT_HEIGHT", h)
            .env("RAMAPORT_MODE", &self.settings.mode)
            .env("RAMAPORT_FPS", fps)
            .env("RAMAPORT_VSYNC", if self.settings.vsync { "1" } else { "0" })
            .env("RAMAPORT_HUD", if self.settings.perf_hud { "1" } else { "0" })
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
        if let Some(slot) = self.slots.iter().find(|s| s.id == self.settings.save_slot)
            && slot.id != "default"
        {
            let _ = fs::create_dir_all(&slot.root);
            cmd.env("SAVEDATA_ROOT", &slot.root);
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
                                app.playing = false;
                                app.stopping = false;
                                match res {
                                    Ok(st) if st.success() => {
                                        app.status = "Ready to Play".to_owned();
                                        app.error = false;
                                    }
                                    Ok(st) => {
                                        app.status = format!("Game exited ({st})");
                                        app.error = true;
                                    }
                                    Err(_) => {
                                        app.status = "Ready to Play".to_owned();
                                        app.error = false;
                                    }
                                }
                            });
                            break;
                        }
                        thread::sleep(std::time::Duration::from_millis(250));
                    }
                });
            }
            Err(err) => {
                self.status = format!("Failed to launch RamaPortGame.exe: {err}");
                self.error = true;
            }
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
    let direct = base.join("PS3_GAME").join("USRDIR").join("EBOOT.elf");
    if direct.is_file() {
        return Some((base.to_path_buf(), direct));
    }
    let inner = base.join("USRDIR").join("EBOOT.elf");
    if inner.is_file() {
        let root = base.parent().unwrap_or(base).to_path_buf();
        return Some((root, inner));
    }
    None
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

fn find_rpcs3_exe() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let candidates = [
        exe_dir.join("tools\\rpcs3\\rpcs3.exe"),
        exe_dir.join("..\\..\\..\\out\\tools\\rpcs3\\rpcs3.exe"),
        PathBuf::from(r"H:\Dev\RamaPort\out\tools\rpcs3\rpcs3.exe"),
    ];
    candidates.into_iter().find(|p| p.is_file())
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
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let candidates = [
        exe_dir.join("game"),
        exe_dir.join("..\\..\\..\\out\\game"),
        PathBuf::from(r"H:\Dev\RamaPort\out\game"),
    ];
    candidates.into_iter().find(|p| is_valid_game_dir(p))
}

fn find_game_exe() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let candidates = [
        exe_dir.join("RamaPort.Runtime").join("RamaPortGame.exe"),
        exe_dir.join("RamaPort.Runtime").join("bin").join("RamaPortGame.exe"),
        exe_dir.join("RamaPortGame.exe"),
        exe_dir.join("..\\..\\..\\ramaport-recomp\\build\\RamaPortGame.exe"),
        PathBuf::from(r"H:\Dev\RamaPort\ramaport-recomp\build\RamaPortGame.exe"),
    ];
    candidates.into_iter().find(|p| p.is_file())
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
    if out.is_empty() || out.eq_ignore_ascii_case("default") {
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

fn discover_save_slots() -> Vec<SaveSlot> {
    let default_root = savedata_dir();
    let default_detail = read_sfo_summary(&default_root.join("BLUS30319-0"))
        .unwrap_or_else(|| "Start or continue your own game.".to_owned());
    let mut slots = vec![SaveSlot {
        id: "default".to_owned(),
        label: "Default Save".to_owned(),
        detail: default_detail,
        root: default_root,
    }];

    if let Ok(entries) = fs::read_dir(save_slots_dir()) {
        let mut extras: Vec<SaveSlot> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !p.is_dir() {
                    return None;
                }
                let id = e.file_name().to_string_lossy().into_owned();
                let detail = read_sfo_summary(&p.join("BLUS30319-0"))
                    .unwrap_or_else(|| "Imported save slot.".to_owned());
                Some(SaveSlot {
                    label: id.replace('_', " "),
                    id,
                    detail,
                    root: p,
                })
            })
            .collect();
        extras.sort_by(|a, b| a.label.cmp(&b.label));
        slots.extend(extras);
    }
    slots
}

fn copy_save_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for name in ["0_DATA.DAT", "0_HEADER.DAT", "ICON0.PNG", "PARAM.SFO"] {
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

fn muted(kit: &Kit, value: impl Into<String>) -> El {
    text(value).font(kit.ty.ui).color(kit.c.text_muted)
}

/// A kit button's press handler from a plain state change.
fn press(f: impl Fn(&mut App) + 'static) -> ui::Press<App> {
    Some(Box::new(move |app: &mut App, _| f(app)))
}

fn header(app: &App, kit: &Kit) -> El {
    let mut brand = row().gap(8.0).center_y().window_drag();
    if let Some(icon) = &app.icon {
        brand = brand.child(el().size(26.0, 26.0).pixels_fit(icon.pixels(), SurfaceFit::Fit));
    }
    brand = brand
        .child(text("RamaPort").font(kit.subheading).color(kit.c.text_strong))
        .child(muted(kit, concat!("v", env!("CARGO_PKG_VERSION"))));
    let tabs = [
        ("Garage", "nav-garage", &icons::FLAG, Page::Garage),
        ("Settings", "nav-settings", &icons::SLIDERS, Page::Settings),
        ("Controls", "nav-controls", &icons::GAMEPAD, Page::Controls),
        ("Saves", "nav-saves", &icons::SAVE, Page::Saves),
        ("Trophies", "nav-trophies", &icons::TROPHY, Page::Trophies),
    ];
    let nav = row().key("navigation").gap(4.0).children(tabs.into_iter().map(|(label, key, glyph, page)| {
        let variant = if app.page == page { ui::Variant::Secondary } else { ui::Variant::Ghost };
        ui::button(
            kit,
            key,
            label,
            Some(glyph),
            variant,
            ui::Size::Regular,
            false,
            press(move |app| {
                app.page = page;
                app.open_select = None;
                match page {
                    Page::Saves => app.refresh_slots(),
                    Page::Trophies => app.load_trophies(),
                    _ => {}
                }
            }),
        )
    }));
    // The window buttons are the launcher's own: Rune doesn't minimize a borderless window.
    let captions = vec![
        ui::icon_button(kit, "win-min", "Minimize", &astryx::icons::MINUS, true, false, ui::Size::Regular, |_: &mut App, tx| {
            tx.minimize()
        }),
        ui::icon_button(kit, "win-close", "Close", &astryx::icons::X, true, true, ui::Size::Regular, |_: &mut App, tx| {
            tx.close_window()
        }),
    ];
    astryx::title_bar::<App>(
        kit,
        brand,
        Some(nav),
        captions,
        WindowButtons { minimize: false, maximize: false, close: false },
    )
    .key("header")
}

/// Choose an ISO or a folder: the welcome page's and the source card's actions.
fn source_actions(app: &App, kit: &Kit) -> El {
    let busy = app.playing || app.preparing;
    row()
        .gap(8.0)
        .center_y()
        .child(ui::button(
            kit,
            "pick-iso",
            "Choose ISO…",
            Some(&icons::PACKAGE),
            ui::Variant::Primary,
            ui::Size::Large,
            busy,
            press(|app| app.pick_iso()),
        ))
        .child(ui::button(
            kit,
            "pick-folder",
            "Choose Folder…",
            Some(&icons::FOLDER_OPEN),
            ui::Variant::Secondary,
            ui::Size::Large,
            busy,
            press(|app| app.pick_folder()),
        ))
}

fn garage(app: &App, kit: &Kit) -> El {
    match &app.cover {
        Some(cover) => el()
            .key("garage-page")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .fill(kit.c.bg_base)
            .transition(Transition::none())
            .child(
                el().key("garage-backdrop-stage")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .dissolve()
                    .child(
                        el().key(format!("garage-bg-{}", app.backdrop_seq))
                            .absolute(0.0, 0.0)
                            .w_full()
                            .h_full()
                            .pixels_fit(cover.pixels(), SurfaceFit::Fill)
                            .surface_anchor(Align::Center, Align::Start)
                            .transition(Transition::opacity())
                            .motion(Spring::new(0.65, 0.0)),
                    ),
            ),
        None => astryx::empty_page(
            kit,
            "welcome-page",
            &icons::PACKAGE,
            "Choose Your Game Source",
            "Select your decrypted Cars: Race-O-Rama (BLUS30319) PS3 ISO or the extracted folder containing PS3_GAME.",
            Some(source_actions(app, kit).mt(8.0)),
        ),
    }
}

/// A launcher select whose open menu is `app.open_select`.
#[allow(clippy::too_many_arguments)]
fn choice(
    app: &App,
    kit: &Kit,
    key: &'static str,
    title: &str,
    current: &str,
    labels: &[String],
    on_choose: impl Fn(&mut App, &str) + Clone + 'static,
    overlays: &mut Vec<El>,
) -> El {
    ui::select(
        kit,
        key,
        title,
        current,
        labels,
        SELECT_WIDTH,
        SELECT_WIDTH,
        Placement::BottomEnd,
        app.playing,
        app.open_select.as_deref() == Some(key),
        move |app: &mut App| {
            app.open_select = if app.open_select.as_deref() == Some(key) { None } else { Some(key.to_owned()) };
        },
        |app: &mut App| app.open_select = None,
        move |app: &mut App, chosen: &str, _| {
            on_choose(app, chosen);
            app.open_select = None;
        },
        overlays,
    )
}

const SELECT_WIDTH: f32 = 176.0;

fn enter_only(transition: Transition) -> Transition {
    transition.springs(SpringPair::new(Spring::new(0.2, 0.0), Spring::NONE))
}

fn settings(app: &App, kit: &Kit, overlays: &mut Vec<El>) -> El {
    let playing = app.playing;
    let owned = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();

    let group_tabs = [SettingsTab::Graphics, SettingsTab::Gameplay, SettingsTab::System];
    let tab_items = vec![
        Tab::new("Display & Graphics"),
        Tab::new("Gameplay & Input"),
        Tab::new("Source & System"),
    ];
    let current_tab = group_tabs.iter().position(|tab| *tab == app.settings_tab).unwrap_or(0);
    let tab_bar = astryx::tabs(
        kit,
        "settings-group-tabs",
        "Settings groups",
        tab_items,
        current_tab,
        move |app: &mut App, i| {
            app.settings_tab = group_tabs[i];
            app.open_select = None;
        },
    );

    let body = match app.settings_tab {
        SettingsTab::Graphics => {
            let size_labels: Vec<String> = SIZES.iter().map(|(_, l)| (*l).to_owned()).collect();
            let current_size =
                SIZES.iter().find(|(k, _)| *k == app.settings.size).map_or(app.settings.size.as_str(), |(_, l)| *l);
            let scale_labels: Vec<String> = RENDER_SCALES.iter().map(|(_, l)| (*l).to_owned()).collect();
            let current_scale = RENDER_SCALES
                .iter()
                .find(|(k, _)| *k == app.settings.render_scale)
                .map_or("Auto (Match Display)", |(_, l)| *l);
            let aniso_labels: Vec<String> = ANISO_MODES.iter().map(|(_, l)| (*l).to_owned()).collect();
            let current_aniso = ANISO_MODES
                .iter()
                .find(|(k, _)| *k == app.settings.aniso)
                .map_or("16× Anisotropic", |(_, l)| *l);

            let preset_btn = |key: &'static str, label: &'static str, sz: &'static str, scale: &'static str, aniso: &'static str, sh: bool| {
                ui::button(
                    kit,
                    key,
                    label,
                    None,
                    ui::Variant::Secondary,
                    ui::Size::Regular,
                    playing,
                    press(move |app| {
                        app.settings.size = sz.to_owned();
                        app.settings.render_scale = scale.to_owned();
                        app.settings.aniso = aniso.to_owned();
                        app.settings.shadows = sh;
                        app.settings.mipmaps = true;
                        app.settings.rate = "60 FPS".to_owned();
                        app.status = format!("Applied {label} Preset");
                        app.error = false;
                    }),
                )
            };
            let presets = astryx::action_card(
                kit,
                "presets",
                "Graphics Presets",
                "Quickly configure resolution, internal scaling, filtering and shadows.",
                vec![
                    preset_btn("preset-perf", "Performance", "1280x720", "1", "4", false),
                    preset_btn("preset-balanced", "Balanced", "1920x1080", "1.5", "8", true),
                    preset_btn("preset-ultra", "Ultra", "2560x1440", "2", "16", true),
                    preset_btn("preset-4k", "4K", "3840x2160", "3", "16", true),
                ],
            );

            let mode = choice(app, kit, "mode-select", "Display Mode", &app.settings.mode, &owned(MODES), |app, chosen| {
                app.settings.mode = chosen.to_owned()
            }, overlays);
            let size = choice(app, kit, "size-select", "Resolution", current_size, &size_labels, |app, chosen| {
                if let Some((k, _)) = SIZES.iter().find(|(_, l)| *l == chosen) {
                    app.settings.size = (*k).to_owned();
                }
            }, overlays);
            let rate = choice(app, kit, "rate-select", "Frame Rate Limit", &app.settings.rate, &owned(RATES), |app, chosen| {
                app.settings.rate = chosen.to_owned()
            }, overlays);
            let vsync = ui::switch(kit, "vsync", "Vertical Sync (VSync)", app.settings.vsync, playing, |app: &mut App, _| {
                app.settings.vsync = !app.settings.vsync
            });

            let render_scale = choice(app, kit, "scale-select", "Internal Resolution", current_scale, &scale_labels, |app, chosen| {
                if let Some((k, _)) = RENDER_SCALES.iter().find(|(_, l)| *l == chosen) {
                    app.settings.render_scale = (*k).to_owned();
                }
            }, overlays);
            let aniso = choice(app, kit, "aniso-select", "Texture Filtering", current_aniso, &aniso_labels, |app, chosen| {
                if let Some((k, _)) = ANISO_MODES.iter().find(|(_, l)| *l == chosen) {
                    app.settings.aniso = (*k).to_owned();
                }
            }, overlays);
            let shadows = ui::switch(kit, "shadows", "Dynamic Shadows", app.settings.shadows, playing, |app: &mut App, _| {
                app.settings.shadows = !app.settings.shadows
            });
            let mipmaps = ui::switch(kit, "mipmaps", "Texture Mipmaps", app.settings.mipmaps, playing, |app: &mut App, _| {
                app.settings.mipmaps = !app.settings.mipmaps
            });
            let perf_hud = ui::switch(kit, "perf-hud", "Performance HUD", app.settings.perf_hud, playing, |app: &mut App, _| {
                app.settings.perf_hud = !app.settings.perf_hud
            });

            let display = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(astryx::section(kit, "Display", None).pb(4.0))
                .child(astryx::field_row(kit, "Display Mode", "", mode))
                .child(astryx::field_row(kit, "Resolution", "", size))
                .child(astryx::field_row(kit, "Frame Rate Limit", "", rate))
                .child(astryx::field_row(kit, "Vertical Sync (VSync)", "", vsync));
            let rendering = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(astryx::section(kit, "Rendering & HUD", None).pb(4.0))
                .child(astryx::field_row(kit, "Internal Resolution", "", render_scale))
                .child(astryx::field_row(kit, "Texture Filtering", "", aniso))
                .child(astryx::field_row(kit, "Dynamic Shadows", "", shadows))
                .child(astryx::field_row(kit, "Texture Mipmaps", "", mipmaps))
                .child(astryx::field_row(kit, "Performance HUD (F1)", "", perf_hud));

            col()
                .key("settings-graphics-content")
                .w_full()
                .gap(16.0)
                .child(presets.key("presets-card"))
                .child(
                    row()
                        .key("graphics-columns")
                        .w_full()
                        .gap(24.0)
                        .child(display.key("graphics-left"))
                        .child(ui::v_divider(kit).key("graphics-col-divider"))
                        .child(rendering.key("graphics-right")),
                )
        }
        SettingsTab::Gameplay => {
            let slide_labels: Vec<String> = SLIDESHOW_INTERVALS.iter().map(|(_, l)| (*l).to_owned()).collect();
            let current_slide = SLIDESHOW_INTERVALS
                .iter()
                .find(|(k, _)| *k == app.settings.slideshow_secs)
                .map_or("4 Seconds", |(_, l)| *l);

            let language = choice(app, kit, "lang-select", "Language", &app.settings.language, &owned(LANGUAGES), |app, chosen| {
                app.settings.language = chosen.to_owned()
            }, overlays);
            let slideshow = choice(app, kit, "slide-select", "Backdrop Slideshow", current_slide, &slide_labels, |app, chosen| {
                if let Some((k, _)) = SLIDESHOW_INTERVALS.iter().find(|(_, l)| *l == chosen) {
                    app.settings.slideshow_secs = (*k).to_owned();
                }
            }, overlays);
            let kbm = ui::switch(kit, "kbm-input", "Keyboard & Mouse Input", app.settings.kbm_input, playing, |app: &mut App, _| {
                app.settings.kbm_input = !app.settings.kbm_input
            });
            let merge_p0 = ui::switch(kit, "merge-p0", "Merge All Controllers on Port 1", app.settings.merge_port0, playing, |app: &mut App, _| {
                app.settings.merge_port0 = !app.settings.merge_port0
            });

            let general = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(astryx::section(kit, "General", None).pb(4.0))
                .child(astryx::field_row(kit, "Language", "", language))
                .child(astryx::field_row(kit, "Backdrop Slideshow", "", slideshow));
            let input = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(astryx::section(kit, "Controllers & Input", None).pb(4.0))
                .child(astryx::field_row(kit, "Keyboard & Mouse Input", "", kbm))
                .child(astryx::field_row(kit, "Merge Controllers on Port 1", "", merge_p0));

            col()
                .key("settings-gameplay-content")
                .w_full()
                .gap(16.0)
                .child(row().w_full().gap(24.0).child(general).child(ui::v_divider(kit)).child(input))
        }
        SettingsTab::System => {
            let source_input = ui::text_input(
                kit,
                "game-dir",
                &app.source_edit,
                "Game Source",
                "PS3 ISO file or folder containing PS3_GAME",
                playing || app.preparing,
                |app: &mut App| &mut app.source_edit,
                |_, _| {},
            )
            .grow(1.0)
            .min_w(0.0);
            let source = astryx::card(
                kit,
                "source",
                col()
                    .w_full()
                    .gap(8.0)
                    .child(text("Game Source").font(kit.ty.ui_medium).color(kit.c.text_strong))
                    .child(
                        text("A decrypted PS3 ISO or the folder containing PS3_GAME (BLUS30319).")
                            .font(kit.ty.small)
                            .color(kit.c.text_muted),
                    )
                    .child(row().w_full().center_y().gap(8.0).child(source_input).child(source_actions(app, kit))),
            );
            let saves_card = astryx::action_card(
                kit,
                "savedata",
                "Save Data",
                "Browse or back up your Cars: Race-O-Rama save slots (BLUS30319).",
                vec![ui::button(
                    kit,
                    "open-saves",
                    "Open Save Folder",
                    Some(&icons::FOLDER_OPEN),
                    ui::Variant::Secondary,
                    ui::Size::Regular,
                    false,
                    press(|_| open_in_shell(&savedata_dir())),
                )],
            );
            let diag_card = astryx::action_card(
                kit,
                "diagnostics",
                "Diagnostics & Shader Cache",
                "Open game.log for troubleshooting or clear compiled D3D12 shader cache.",
                vec![
                    ui::button(
                        kit,
                        "open-log",
                        "Open Game Log",
                        Some(&icons::FOLDER_OPEN),
                        ui::Variant::Secondary,
                        ui::Size::Regular,
                        false,
                        press(|app| {
                            let log = profile_dir().join("game.log");
                            if log.is_file() {
                                open_in_shell(&log);
                            } else {
                                open_in_shell(&profile_dir());
                                app.status = "No game.log yet — opened profile folder".to_owned();
                                app.error = false;
                            }
                        }),
                    ),
                    ui::button(
                        kit,
                        "clear-shaders",
                        "Clear Shader Cache",
                        Some(&astryx::icons::ROTATE_CCW),
                        ui::Variant::Secondary,
                        ui::Size::Regular,
                        playing,
                        press(|app| {
                            if let Some(sc) = shadercache_dir() {
                                let _ = fs::remove_dir_all(&sc);
                                let _ = fs::create_dir_all(&sc);
                                app.status = "Shader cache cleared".to_owned();
                                app.error = false;
                            }
                        }),
                    ),
                ],
            );
            col()
                .key("settings-system-content")
                .w_full()
                .gap(12.0)
                .child(source.key("source-card"))
                .child(saves_card.key("saves-card"))
                .child(diag_card.key("diag-card"))
        }
    };

    let actions = row()
        .gap(8.0)
        .child(ui::button(
            kit,
            "reset-settings",
            "Restore Defaults",
            Some(&astryx::icons::ROTATE_CCW),
            ui::Variant::Secondary,
            ui::Size::Large,
            playing,
            press(|app| {
                let dir = app.settings.game_dir.clone();
                app.settings = Settings::default();
                app.settings.game_dir = dir;
                let _ = app.settings.save(&app.settings_path);
                app.schedule_backdrop_timer();
                app.status = "Restored Default Settings".to_owned();
                app.error = false;
            }),
        ))
        .child(ui::button(
            kit,
            "save-settings",
            "Save Settings",
            Some(&icons::SAVE),
            ui::Variant::Primary,
            ui::Size::Large,
            playing,
            press(|app| {
                app.settings.game_dir = app.source_edit.text.trim().to_owned();
                let _ = app.settings.save(&app.settings_path);
                app.reload_artwork();
                app.status = "Settings Saved".to_owned();
                app.error = false;
            }),
        ));

    let scroll_key = match app.settings_tab {
        SettingsTab::Graphics => "settings-graphics-scroll",
        SettingsTab::Gameplay => "settings-gameplay-scroll",
        SettingsTab::System => "settings-system-scroll",
    };

    col()
        .key("settings-page")
        .grow(1.0)
        .min_h(0.0)
        .fill(kit.c.page)
        .items_stretch()
        .gap(14.0)
        .px(astryx::layout::PAGE_INSET)
        .pt(20.0)
        .transition(Transition::none())
        .child(astryx::page_header(kit, "Settings", "Graphics, gameplay, input and the game source.", vec![actions]))
        .child(tab_bar)
        .child(
            ui::scroll_area(kit, scroll_key, body.pb(12.0)).transition(enter_only(
                Transition::offset(0.0, 8.0).combined(Transition::opacity()),
            )),
        )
}

fn footer(app: &App, kit: &Kit) -> El {
    let status = col()
        .min_w(0.0)
        .gap(3.0)
        .child(text(&app.status).font(kit.ty.ui).color(if app.error { kit.c.danger.fg } else { kit.c.text_base }))
        .child(
            text(format!(
                "{}  ·  {}  ·  {}  ·  D3D12",
                app.settings.size.replace('x', " × "),
                app.settings.rate,
                app.settings.mode
            ))
            .font(kit.ty.small)
            .color(kit.c.text_muted),
        );
    let play = if app.playing {
        let label = if app.stopping { "Stopping…" } else { "Stop" };
        ui::button(
            kit,
            "footer-play-action",
            label,
            Some(&astryx::icons::SQUARE),
            ui::Variant::Destructive,
            ui::Size::Large,
            false,
            if app.stopping { None } else { press(|app| app.stop_game()) },
        )
    } else {
        ui::button(
            kit,
            "footer-play-action",
            "Play",
            Some(&astryx::icons::PLAY),
            ui::Variant::Primary,
            ui::Size::Large,
            app.preparing,
            press(|app| app.launch_game()),
        )
    }
    .w(124.0)
    .transition(Transition::none());
    astryx::status_bar(kit, status, vec![play]).key("footer").min_h(64.0)
}

const CONTROL_ROWS: &[(&str, &str, &str, &str)] = &[
    ("Accelerate", "W / Up", "R2 / Cross", "RT / A"),
    ("Brake / Reverse", "S / Down", "L2 / Square", "LT / X"),
    ("Steer Left / Right", "A / D / Left / Right", "Left Stick / D-Pad", "Left Stick / D-Pad"),
    ("Boost / Nitro", "Left Shift / Space", "Circle", "B"),
    ("Powerslide / Drift", "Left Ctrl", "L1", "LB"),
    ("Jump / Hop", "E", "R1 / Cross", "RB / A"),
    ("Air Tricks / Tilt", "Arrow Keys", "Right Stick", "Right Stick"),
    ("Horn / Taunt", "H", "Triangle", "Y"),
    ("Look Back", "C", "L3 / R3", "LS / RS"),
    ("Reset Car", "R", "Select", "View / Back"),
    ("Pause Menu", "Esc / Enter", "Start / Options", "Menu / Start"),
    ("Toggle Performance HUD", "F1", "F1 (Keyboard)", "F1 (Keyboard)"),
    ("Toggle Fullscreen", "Alt + Enter", "Alt + Enter", "Alt + Enter"),
];

fn page_frame(kit: &Kit, key: &'static str, title: &str, subtitle: &str, actions: Vec<El>) -> El {
    col()
        .key(key)
        .grow(1.0)
        .min_h(0.0)
        .fill(kit.c.page)
        .items_stretch()
        .gap(16.0)
        .px(astryx::layout::PAGE_INSET)
        .pt(20.0)
        .transition(Transition::none())
        .child(astryx::page_header(kit, title, subtitle, actions))
}

fn controls(app: &App, kit: &Kit) -> El {
    let mut style = TableStyle::from_kit(kit);
    style.row_height = 40.0;
    let table = Table::new(
        |app: &App| &app.controls_table,
        |app: &mut App| &mut app.controls_table,
        |_| CONTROL_ROWS.len(),
        |_, i| format!("ctrl-{i}").into(),
    )
    .style(style)
    .column(TableColumn::new("action", "Action").flex(1.2))
    .column(TableColumn::new("keyboard", "Keyboard").flex(1.0))
    .column(TableColumn::new("playstation", "PlayStation").flex(1.0))
    .column(TableColumn::new("xbox", "Xbox").flex(1.0))
    .cell(|_, i, col_id| {
        let (act, kb, ps, xb) = CONTROL_ROWS[i];
        let k = ui::theme();
        match col_id {
            "action" => Cell::el(text(act).font(k.ty.ui_medium).color(k.c.text_strong)),
            "keyboard" => Cell::el(muted(k, kb)),
            "playstation" => Cell::el(text(ps).font(k.ty.ui).color(k.c.text_base)),
            _ => Cell::el(text(xb).font(k.ty.ui).color(k.c.text_base)),
        }
    })
    .build(app, kit);

    page_frame(
        kit,
        "controls-page",
        "Controls",
        "DualSense, DualShock 4, Xbox controller and keyboard mappings.",
        vec![],
    )
    .child(
        el().w_full()
            .grow(1.0)
            .min_h(0.0)
            .pb(16.0)
            .child(table)
            .transition(enter_only(
                Transition::offset(0.0, 8.0).combined(Transition::opacity()),
            )),
    )
}

fn save_row(app: &App, kit: &Kit, slot: &SaveSlot) -> El {
    let active = app.settings.save_slot == slot.id;
    let control = if active {
        astryx::status_badge(kit, &icons::CHECK, "Active", Some(kit.c.success))
    } else {
        let id = slot.id.clone();
        let label = slot.label.clone();
        ui::button(
            kit,
            format!("use-save-{}", slot.id),
            "Use",
            Some(&icons::CHECK),
            ui::Variant::Secondary,
            ui::Size::Large,
            app.playing,
            press(move |app| {
                app.settings.save_slot = id.clone();
                let _ = app.settings.save(&app.settings_path);
                app.status = format!("Active Save: {label}");
                app.error = false;
            }),
        )
    };
    let slot_for_export = slot.clone();
    let export = ui::button(
        kit,
        format!("export-save-{}", slot.id),
        "Export…",
        Some(&icons::SAVE),
        ui::Variant::Ghost,
        ui::Size::Large,
        app.playing,
        press(move |app| app.export_save_slot(&slot_for_export)),
    );
    astryx::action_card(
        kit,
        &format!("save-row-{}", slot.id),
        &slot.label,
        &slot.detail,
        vec![export, control],
    )
}

fn saves(app: &App, kit: &Kit) -> El {
    let mut list = col().w_full().gap(8.0);
    if let Some(slot) = app.slots.iter().find(|s| s.id == "default") {
        list = list.child(save_row(app, kit, slot));
    }
    let imported: Vec<&SaveSlot> = app.slots.iter().filter(|s| s.id != "default").collect();
    if !imported.is_empty() {
        list = list.child(astryx::section(kit, "Imported Saves", None).pt(12.0).key("saves-imported"));
        for slot in imported {
            list = list.child(save_row(app, kit, slot));
        }
    }
    let actions = row()
        .gap(8.0)
        .child(ui::button(
            kit,
            "open-saves-folder",
            "Open Folder",
            Some(&icons::FOLDER_OPEN),
            ui::Variant::Secondary,
            ui::Size::Large,
            false,
            press(|_| open_in_shell(&savedata_dir())),
        ))
        .child(ui::button(
            kit,
            "import-save",
            "Import Save…",
            Some(&icons::UPLOAD),
            ui::Variant::Primary,
            ui::Size::Large,
            app.playing,
            press(|app| app.import_save_folder()),
        ));
    page_frame(
        kit,
        "saves-page",
        "Saves",
        "Your own progress and any decrypted PS3 saves you imported.",
        vec![actions],
    )
    .child(
        ui::scroll_area(kit, "saves-scroll", list.pb(12.0)).transition(enter_only(
            Transition::offset(0.0, 8.0).combined(Transition::opacity()),
        )),
    )
}

fn trophies_page(app: &App, kit: &Kit) -> El {
    let summary = match &app.trophies {
        Some(Ok(rows)) => {
            let unlocked = rows.iter().filter(|t| app.unlocked_trophies.contains(&t.id)).count();
            format!("{unlocked} / {} Unlocked", rows.len())
        }
        _ => String::new(),
    };
    let mut summary_el = row().w(150.0).justify_end().center_y();
    if !summary.is_empty() {
        summary_el = summary_el.child(
            text(summary)
                .font(kit.ty.ui)
                .color(kit.c.text_base)
                .key("trophies-summary")
                .transition(Transition::none()),
        );
    }
    let active_slot = app
        .slots
        .iter()
        .find(|s| s.id == app.settings.save_slot)
        .map_or("Default Save", |s| s.label.as_str());
    let page = page_frame(kit, "trophies-page", "Trophies", active_slot, vec![summary_el]);

    match &app.trophies {
        Some(Ok(_)) => {
            let mut style = TableStyle::from_kit(kit);
            style.row_height = 52.0;
            let table = Table::new(
                |app: &App| &app.trophy_table,
                |app: &mut App| &mut app.trophy_table,
                |app: &App| app.trophies.as_ref().and_then(|c| c.as_ref().ok()).map_or(0, Vec::len),
                |app: &App, i| {
                    app.trophies
                        .as_ref()
                        .and_then(|c| c.as_ref().ok())
                        .map_or("".into(), |rows| rows[i].id.to_string().into())
                },
            )
            .style(style)
            .column(TableColumn::new("icon", "").width(56.0))
            .column(TableColumn::new("trophy", "Trophy").flex(1.0))
            .column(TableColumn::new("tier", "Tier").width(100.0))
            .column(TableColumn::new("status", "Status").width(106.0))
            .cell(move |app: &App, i, column| {
                let Some(t) = app.trophies.as_ref().and_then(|c| c.as_ref().ok()).and_then(|rows| rows.get(i)) else {
                    return Cell::text("");
                };
                let unlocked = app.unlocked_trophies.contains(&t.id);
                let k = ui::theme();
                let ink = rune::color::hex(t.tier.color_hex()).unwrap_or(k.c.text_base);
                match column {
                    "icon" => Cell::el(
                        match &t.icon {
                            Some(image) => el()
                                .size(36.0, 36.0)
                                .radius(k.radius.md)
                                .pixels_fit(image.pixels(), SurfaceFit::Fit),
                            None => el()
                                .size(36.0, 36.0)
                                .center()
                                .radius(k.radius.md)
                                .fill(k.c.layer_02)
                                .child(rune::icon(&icons::TROPHY, 18.0).color(ink).a11y_hidden()),
                        }
                        .opacity(if unlocked { 1.0 } else { 0.65 }),
                    ),
                    "trophy" => Cell::el(
                        col()
                            .min_w(0.0)
                            .gap(3.0)
                            .child(text(&t.name).font(k.ty.ui_medium).color(k.c.text_strong))
                            .child(muted(k, &t.detail).truncate()),
                    ),
                    "tier" => Cell::el(text(t.tier.label()).font(k.ty.ui).color(ink)),
                    _ => Cell::el(if unlocked {
                        astryx::status_badge(k, &icons::CHECK, "Unlocked", Some(k.c.success))
                    } else {
                        astryx::status_badge(k, &icons::LOCK, "Locked", None)
                    }),
                }
            })
            .build(app, kit);
            page.child(
                el().w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .pb(16.0)
                    .child(table)
                    .transition(enter_only(
                        Transition::offset(0.0, 8.0).combined(Transition::opacity()),
                    )),
            )
        }
        Some(Err(err)) => page
            .child(text("Could Not Load Trophies").font(kit.ty.ui_medium).color(kit.c.danger.fg))
            .child(muted(kit, err)),
        None => page.child(muted(kit, "Loading Trophies…")),
    }
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let kit = ui::theme();
    let mut overlays = Vec::new();
    let page = match app.page {
        Page::Garage => garage(app, kit),
        Page::Settings => settings(app, kit, &mut overlays),
        Page::Controls => controls(app, kit),
        Page::Saves => saves(app, kit),
        Page::Trophies => trophies_page(app, kit),
    };
    let shell = col()
        .key("shell")
        .w_full()
        .h_full()
        .fill(kit.c.page)
        .items_stretch()
        .child(header(app, kit))
        .child(page)
        .child(footer(app, kit));
    astryx::root(shell, overlays)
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
            view,
        )
    };
    let native_window = Rc::new(RefCell::new(None));
    let remember_window = native_window.clone();
    let app = RuneApp::new(spec).on_window(move |window| {
        #[cfg(windows)]
        center_window(window);
        *remember_window.borrow_mut() = Some(window.clone());
    });
    let handle = app.handle();
    app.init(move || App::open(handle, native_window))
        .window_options(WindowOptions {
            borderless: true,
            ..WindowOptions::default()
        })
        .run();
}
