#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod astryx;
mod icons;
mod iso;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;

use rune::{
    Align, App as RuneApp, AppHandle, AppSpec, Cx, El, Image, ImageCache, SurfaceFit, TextEdit,
    TextStyle, Transition, Tx, WindowHandle, WindowOptions, col, el, row, text,
};

use crate::astryx::{Placement, Size, Theme, Variant};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Garage,
    Settings,
}

#[derive(Clone)]
struct Settings {
    game_dir: String,
    size: String,
    mode: String,
    rate: String,
    vsync: bool,
    language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_dir: String::new(),
            size: "1920x1080".to_owned(),
            mode: "Windowed".to_owned(),
            rate: "60 FPS".to_owned(),
            vsync: true,
            language: "English".to_owned(),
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
                    match k {
                        "game_dir" => s.game_dir = v.to_owned(),
                        "size" => s.size = v.to_owned(),
                        "mode" => s.mode = v.to_owned(),
                        "rate" => s.rate = v.to_owned(),
                        "vsync" => s.vsync = v != "0" && !v.eq_ignore_ascii_case("false"),
                        "language" => s.language = v.to_owned(),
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
        let body = format!(
            "game_dir={}\nsize={}\nmode={}\nrate={}\nvsync={}\nlanguage={}\n",
            self.game_dir,
            self.size,
            self.mode,
            self.rate,
            if self.vsync { 1 } else { 0 },
            self.language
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
    page: Page,
    settings: Settings,
    settings_path: PathBuf,
    source_edit: TextEdit,
    open_select: Option<String>,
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
        Self {
            handle,
            window,
            cache: None,
            icon: None,
            cover: None,
            page: if smoke_page.as_deref() == Some("settings") { Page::Settings } else { Page::Garage },
            settings,
            settings_path,
            source_edit,
            open_select: None,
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
        self.cache = Some(Arc::new(ImageCache::new(wake)));
        self.reload_artwork();
    }

    fn reload_artwork(&mut self) {
        let Some(cache) = self.cache.clone() else {
            return;
        };
        let src = PathBuf::from(self.settings.game_dir.trim());
        let (cover_bytes, icon_bytes) = if is_iso_file(&src) {
            (
                iso::read_file(&src, "PS3_GAME/PIC1.PNG").ok(),
                iso::read_file(&src, "PS3_GAME/ICON0.PNG").ok(),
            )
        } else {
            let ps3_game = if src.join("PS3_GAME").is_dir() {
                src.join("PS3_GAME")
            } else {
                src
            };
            (
                fs::read(ps3_game.join("PIC1.PNG")).ok(),
                fs::read(ps3_game.join("ICON0.PNG")).ok(),
            )
        };
        self.cover = cover_bytes.map(|b| cache.load(b));
        self.icon = icon_bytes.map(|b| cache.load(b));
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
        cmd.arg(&eboot_elf)
            .env("PS3_VFS_ROOT", &vfs_root)
            .env("PS3_VERBOSE", "0")
            .env("PS3_TITLE", "Cars: Race-O-Rama")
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
            .env("RAMAPORT_LANG", &self.settings.language);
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
        exe_dir.join("RamaPortGame.exe"),
        exe_dir.join("RamaPort.Runtime").join("RamaPortGame.exe"),
        exe_dir.join("..\\..\\..\\ramaport-recomp\\build\\RamaPortGame.exe"),
        PathBuf::from(r"H:\Dev\RamaPort\ramaport-recomp\build\RamaPortGame.exe"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn body(kit: &Theme, value: impl Into<String>) -> El {
    text(value).font(kit.ty.ui).color(kit.c.text_base)
}

fn muted(kit: &Theme, value: impl Into<String>) -> El {
    text(value).font(kit.ty.ui).color(kit.c.text_muted)
}

fn medium(kit: &Theme, value: &str) -> El {
    text(value).font(kit.ty.ui_medium).color(kit.c.text_base)
}

fn section_header(kit: &Theme, title: &str) -> El {
    col()
        .w_full()
        .gap(6.0)
        .pb(4.0)
        .child(medium(kit, title))
        .child(astryx::divider(kit))
}

fn setting_row(kit: &Theme, label: &str, control: El) -> El {
    row()
        .w_full()
        .h(34.0)
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(body(kit, label))
        .child(control)
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let kit = Theme::neutral_dark();
    let mut overlays = Vec::new();
    let playing = app.playing;

    let mut brand = row().gap(8.0).center_y().window_drag();
    if let Some(ic) = &app.icon {
        brand = brand.child(el().size(28.0, 28.0).pixels_fit(ic.pixels(), SurfaceFit::Fit));
    }
    brand = brand
        .child(
            text("RamaPort")
                .font(TextStyle::new(17.0, 650.0))
                .color(kit.c.text_base),
        )
        .child(muted(&kit, concat!("v", env!("CARGO_PKG_VERSION"))));

    let nav_btn = |key: &str, label: &str, glyph: &'static rune::Icon, page: Page| {
        let active = app.page == page;
        astryx::button(
            &kit,
            key,
            label,
            Some(glyph),
            if active { Variant::Secondary } else { Variant::Ghost },
            Size::Regular,
            false,
            Some(Box::new(move |app: &mut App, _| {
                app.page = page;
                app.open_select = None;
            })),
        )
    };

    let nav = row()
        .gap(6.0)
        .center_y()
        .child(nav_btn("nav-garage", "Garage", &icons::FLAG, Page::Garage))
        .child(nav_btn(
            "nav-settings",
            "Settings",
            &icons::SETTINGS,
            Page::Settings,
        ));

    let win_btns = row()
        .gap(6.0)
        .center_y()
        .child(astryx::icon_button(
            &kit,
            "win-min",
            "Minimize",
            &icons::MINIMIZE,
            true,
            false,
            Size::Large,
            |_: &mut App, tx| {
                tx.minimize();
            },
        ))
        .child(astryx::icon_button(
            &kit,
            "win-close",
            "Close",
            &icons::CLOSE,
            true,
            true,
            Size::Large,
            |_: &mut App, tx| {
                tx.close_window();
            },
        ));

    let header = row()
        .key("header")
        .h(52.0)
        .px(18.0)
        .gap(12.0)
        .fill(kit.c.layer_01)
        .center_y()
        .child(brand)
        .child(el().grow(1.0).h_full().window_drag())
        .child(nav)
        .child(el().grow(1.0).h_full().window_drag())
        .child(win_btns);

    let main_content = match app.page {
        Page::Garage => {
            if let Some(cover) = &app.cover {
                el().key("garage-page")
                    .grow(1.0)
                    .min_h(0.0)
                    .w_full()
                    .fill(kit.c.bg_base)
                    .pixels_fit(cover.pixels(), SurfaceFit::Fill)
                    .surface_anchor(Align::Center, Align::End)
            } else {
                col()
                    .key("welcome-page")
                    .grow(1.0)
                    .min_h(0.0)
                    .w_full()
                    .center()
                    .gap(12.0)
                    .fill(kit.c.bg_base)
                    .child(
                        text("Cars: Race-O-Rama (BLUS30319)")
                            .font(TextStyle::new(20.0, 650.0))
                            .color(kit.c.text_base),
                    )
                    .child(muted(
                        &kit,
                        "Select your decrypted PS3 ISO or extracted folder containing PS3_GAME.",
                    ))
                    .child(
                        row()
                            .gap(8.0)
                            .child(astryx::button(
                                &kit,
                                "pick-iso",
                                "Choose ISO…",
                                Some(&icons::PACKAGE),
                                Variant::Primary,
                                Size::Regular,
                                false,
                                Some(Box::new(|app: &mut App, _| app.pick_iso())),
                            ))
                            .child(astryx::button(
                                &kit,
                                "pick-game",
                                "Choose Folder…",
                                Some(&icons::FOLDER),
                                Variant::Secondary,
                                Size::Regular,
                                false,
                                Some(Box::new(|app: &mut App, _| app.pick_folder())),
                            )),
                    )
            }
        }
        Page::Settings => {
            let size_labels: Vec<String> = SIZES.iter().map(|(_, l)| (*l).to_owned()).collect();
            let current_size = SIZES
                .iter()
                .find(|(k, _)| *k == app.settings.size)
                .map_or(app.settings.size.as_str(), |(_, l)| *l);
            let size_sel = astryx::select(
                &kit,
                "size-select",
                "Resolution",
                current_size,
                &size_labels,
                190.0,
                210.0,
                Placement::BottomEnd,
                playing,
                app.open_select.as_deref() == Some("size-select"),
                |app: &mut App| {
                    app.open_select = if app.open_select.as_deref() == Some("size-select") {
                        None
                    } else {
                        Some("size-select".to_owned())
                    };
                },
                |app: &mut App| app.open_select = None,
                |app: &mut App, chosen: &str, _| {
                    if let Some((k, _)) = SIZES.iter().find(|(_, l)| *l == chosen) {
                        app.settings.size = (*k).to_owned();
                    }
                    app.open_select = None;
                },
                &mut overlays,
            );

            let mode_labels: Vec<String> = MODES.iter().map(|s| (*s).to_owned()).collect();
            let mode_sel = astryx::select(
                &kit,
                "mode-select",
                "Display Mode",
                &app.settings.mode,
                &mode_labels,
                190.0,
                190.0,
                Placement::BottomEnd,
                playing,
                app.open_select.as_deref() == Some("mode-select"),
                |app: &mut App| {
                    app.open_select = if app.open_select.as_deref() == Some("mode-select") {
                        None
                    } else {
                        Some("mode-select".to_owned())
                    };
                },
                |app: &mut App| app.open_select = None,
                |app: &mut App, chosen: &str, _| {
                    app.settings.mode = chosen.to_owned();
                    app.open_select = None;
                },
                &mut overlays,
            );

            let rate_labels: Vec<String> = RATES.iter().map(|s| (*s).to_owned()).collect();
            let rate_sel = astryx::select(
                &kit,
                "rate-select",
                "Frame Rate Limit",
                &app.settings.rate,
                &rate_labels,
                190.0,
                190.0,
                Placement::BottomEnd,
                playing,
                app.open_select.as_deref() == Some("rate-select"),
                |app: &mut App| {
                    app.open_select = if app.open_select.as_deref() == Some("rate-select") {
                        None
                    } else {
                        Some("rate-select".to_owned())
                    };
                },
                |app: &mut App| app.open_select = None,
                |app: &mut App, chosen: &str, _| {
                    app.settings.rate = chosen.to_owned();
                    app.open_select = None;
                },
                &mut overlays,
            );

            let lang_labels: Vec<String> = LANGUAGES.iter().map(|s| (*s).to_owned()).collect();
            let lang_sel = astryx::select(
                &kit,
                "lang-select",
                "Language",
                &app.settings.language,
                &lang_labels,
                190.0,
                190.0,
                Placement::BottomEnd,
                playing,
                app.open_select.as_deref() == Some("lang-select"),
                |app: &mut App| {
                    app.open_select = if app.open_select.as_deref() == Some("lang-select") {
                        None
                    } else {
                        Some("lang-select".to_owned())
                    };
                },
                |app: &mut App| app.open_select = None,
                |app: &mut App, chosen: &str, _| {
                    app.settings.language = chosen.to_owned();
                    app.open_select = None;
                },
                &mut overlays,
            );

            let left = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .child(section_header(&kit, "Display"))
                .child(setting_row(&kit, "Display Mode", mode_sel))
                .child(setting_row(&kit, "Resolution", size_sel))
                .child(setting_row(&kit, "Frame Rate Limit", rate_sel))
                .child(setting_row(
                    &kit,
                    "Vertical Sync (VSync)",
                    astryx::switch(
                        &kit,
                        "vsync",
                        "VSync",
                        app.settings.vsync,
                        playing,
                        |app: &mut App, _| app.settings.vsync = !app.settings.vsync,
                    ),
                ));

            let right = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .child(section_header(&kit, "Game & Source"))
                .child(setting_row(&kit, "Language", lang_sel))
                .child(
                    col()
                        .w_full()
                        .pt(6.0)
                        .gap(8.0)
                        .padding(12.0)
                        .fill(kit.c.layer_01)
                        .radius(kit.radius.md)
                        .child(medium(&kit, "Game Source (ISO or Folder — BLUS30319)"))
                        .child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .center_y()
                                .child(
                                    astryx::text_input(
                                        &kit,
                                        "game-dir",
                                        &app.source_edit,
                                        "Game Source",
                                        "PS3 ISO file or folder containing PS3_GAME",
                                        playing || app.preparing,
                                        |app: &mut App| &mut app.source_edit,
                                        |_, _| {},
                                    )
                                    .grow(1.0)
                                    .min_w(0.0),
                                )
                                .child(astryx::button(
                                    &kit,
                                    "browse-iso",
                                    "ISO…",
                                    Some(&icons::PACKAGE),
                                    Variant::Secondary,
                                    Size::Regular,
                                    playing || app.preparing,
                                    Some(Box::new(|app: &mut App, _| app.pick_iso())),
                                ))
                                .child(astryx::button(
                                    &kit,
                                    "browse-dir",
                                    "Folder…",
                                    Some(&icons::FOLDER),
                                    Variant::Secondary,
                                    Size::Regular,
                                    playing || app.preparing,
                                    Some(Box::new(|app: &mut App, _| app.pick_folder())),
                                )),
                        ),
                );

            let top = row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    text("Settings")
                        .font(rune::tok::type_::TITLE)
                        .color(kit.c.text_base),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(astryx::button(
                            &kit,
                            "reset-settings",
                            "Restore Defaults",
                            Some(&icons::RESET),
                            Variant::Secondary,
                            Size::Regular,
                            playing,
                            Some(Box::new(|app: &mut App, _| {
                                let dir = app.settings.game_dir.clone();
                                app.settings = Settings::default();
                                app.settings.game_dir = dir;
                                let _ = app.settings.save(&app.settings_path);
                                app.status = "Restored default settings".to_owned();
                                app.error = false;
                            })),
                        ))
                        .child(astryx::button(
                            &kit,
                            "save-settings",
                            "Save Settings",
                            Some(&icons::SAVE),
                            Variant::Primary,
                            Size::Regular,
                            playing,
                            Some(Box::new(|app: &mut App, _| {
                                app.settings.game_dir = app.source_edit.text.trim().to_owned();
                                let _ = app.settings.save(&app.settings_path);
                                app.reload_artwork();
                                app.status = "Settings saved".to_owned();
                                app.error = false;
                            })),
                        )),
                );

            col()
                .key("settings-page")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .px(24.0)
                .py(18.0)
                .gap(16.0)
                .fill(kit.c.bg_base)
                .child(top)
                .child(
                    row()
                        .w_full()
                        .gap(24.0)
                        .child(left)
                        .child(astryx::v_divider(&kit))
                        .child(right),
                )
        }
    };

    let play_action = if playing {
        let label = if app.stopping { "Stopping…" } else { "Stop" };
        astryx::button(
            &kit,
            "footer-play-action",
            label,
            Some(&icons::STOP),
            Variant::Destructive,
            Size::Regular,
            false,
            (!app.stopping).then(|| {
                let f: Box<dyn Fn(&mut App, &mut Tx) + 'static> =
                    Box::new(|app: &mut App, _| app.stop_game());
                f
            }),
        )
    } else {
        astryx::button(
            &kit,
            "footer-play-action",
            "Play",
            Some(&icons::PLAY),
            Variant::Primary,
            Size::Regular,
            false,
            Some(Box::new(|app: &mut App, _| app.launch_game())),
        )
    }
    .w(124.0)
    .transition(Transition::none());

    let size_short = app.settings.size.replace('x', " × ");
    let footer = row()
        .key("footer")
        .h(70.0)
        .px(22.0)
        .center_y()
        .gap(14.0)
        .fill(kit.c.layer_01)
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(3.0)
                .child(body(&kit, &app.status).color(if app.error {
                    kit.c.danger.fg
                } else {
                    kit.c.text_base
                }))
                .child(muted(
                    &kit,
                    format!(
                        "{size_short}  ·  {}  ·  {}  ·  D3D12",
                        app.settings.rate, app.settings.mode
                    ),
                )),
        )
        .child(play_action);

    let shell = col()
        .key("shell")
        .w_full()
        .h_full()
        .fill(kit.c.bg_base)
        .child(header)
        .child(main_content)
        .child(footer);

    astryx::root(shell, overlays)
}

fn main() {
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    let spec = AppSpec {
        setup: Some(App::setup),
        min_size: Some((860.0, 520.0)),
        ..AppSpec::new(
            "RamaPort",
            (960.0, 580.0),
            || unreachable!("initialized via init()"),
            view,
        )
    };
    let native_window = Rc::new(RefCell::new(None));
    let remember_window = native_window.clone();
    let app = RuneApp::new(spec).on_window(move |window| {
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
