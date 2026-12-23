use std::sync::Arc;

use rune::{
    Align, Cx, Edge, El, Icon, Image, ImageCache, Spring, SpringPair, SurfaceFit, Transition, col,
    el, row, text,
};

use crate::astryx::{self, Cell, Kit, Tab, Table, TableColumn, TableStyle, Tone, WindowButtons};
use crate::kit::{self as ui, Placement};

use crate::icons;
use crate::{
    ANISO_MODES, App, BUTTON_ICONS, FOV_SCALES, KEY_CHOICES, LANGUAGES, MODES, Page, RATES, RENDER_SCALES,
    UW_HUD_MODES,
    SIZES, SLIDESHOW_INTERVALS, SaveSlot, Settings, SettingsTab, ToastNotice,
};

const ICON: &[u8] = include_bytes!("../../../assets/ramaport-launcher.png");
const DUALSHOCK_STICK: &[u8] =
    include_bytes!("../../../assets/pads/icons/playstation/playstation_stick_l.png");
const XBOX_STICK: &[u8] = include_bytes!("../../../assets/pads/icons/xbox/xbox_stick_l.png");

macro_rules! pad_art {
    ($system:literal, $name:literal) => {
        include_bytes!(concat!(
            "../../../assets/pads/icons/",
            $system,
            "/",
            $name,
            ".png"
        ))
    };
}

const DUALSHOCK_ART: [&[u8]; 15] = [
    pad_art!("playstation", "playstation_trigger_r2"),
    pad_art!("playstation", "playstation_trigger_l2"),
    pad_art!("playstation", "playstation_button_color_square"),
    pad_art!("playstation", "playstation_button_color_cross"),
    pad_art!("playstation", "playstation_button_color_circle"),
    pad_art!("playstation", "playstation4_button_options"),
    pad_art!("playstation", "playstation_button_color_triangle"),
    pad_art!("playstation", "playstation_trigger_l1"),
    pad_art!("playstation", "playstation_trigger_r1"),
    pad_art!("playstation", "playstation_button_l3"),
    pad_art!("playstation", "playstation_button_r3"),
    pad_art!("playstation", "playstation_dpad_up"),
    pad_art!("playstation", "playstation_dpad_down"),
    pad_art!("playstation", "playstation_dpad_left"),
    pad_art!("playstation", "playstation_dpad_right"),
];

const XBOX_ART: [&[u8]; 15] = [
    pad_art!("xbox", "xbox_rt"),
    pad_art!("xbox", "xbox_lt"),
    pad_art!("xbox", "xbox_button_color_x"),
    pad_art!("xbox", "xbox_button_color_a"),
    pad_art!("xbox", "xbox_button_color_b"),
    pad_art!("xbox", "xbox_button_menu"),
    pad_art!("xbox", "xbox_button_color_y"),
    pad_art!("xbox", "xbox_lb"),
    pad_art!("xbox", "xbox_rb"),
    pad_art!("xbox", "xbox_ls"),
    pad_art!("xbox", "xbox_rs"),
    pad_art!("xbox", "xbox_dpad_up"),
    pad_art!("xbox", "xbox_dpad_down"),
    pad_art!("xbox", "xbox_dpad_left"),
    pad_art!("xbox", "xbox_dpad_right"),
];

/// Remappable controller actions in `DUALSHOCK_ART` / `XBOX_ART` order.
const PAD_ACTIONS: [&str; 15] = [
    "Accelerate", "Brake / Reverse", "Handbrake / Cancel", "Confirm / Jump", "Boost / Nitro",
    "Pause Menu", "Horn / Taunt", "Powerslide / Drift", "Jump / Hop", "Look Back",
    "Camera / Tricks", "Menu Up", "Menu Down", "Menu Left", "Menu Right",
];

const DUALSHOCK_LABELS: [&str; 15] = [
    "R2", "L2", "Square", "Cross", "Circle", "Options", "Triangle", "L1", "R1", "L3", "R3",
    "D-Pad Up", "D-Pad Down", "D-Pad Left", "D-Pad Right",
];

const XBOX_LABELS: [&str; 15] = [
    "RT", "LT", "X", "A", "B", "Menu", "Y", "LB", "RB", "LS", "RS", "D-Pad Up", "D-Pad Down",
    "D-Pad Left", "D-Pad Right",
];

const COFFEE_URL: &str = "https://afkarxyz.gumroad.com/coffee";

pub struct Artwork {
    pub cache: Arc<ImageCache>,
    icon: Image,
    dualshock_stick: Image,
    xbox_stick: Image,
    dualshock: [Image; 15],
    xbox: [Image; 15],
}

impl Artwork {
    pub fn load(cache: Arc<ImageCache>) -> Self {
        Self {
            icon: cache.load(ICON),
            dualshock_stick: cache.load(DUALSHOCK_STICK),
            xbox_stick: cache.load(XBOX_STICK),
            dualshock: DUALSHOCK_ART.map(|bytes| cache.load(bytes)),
            xbox: XBOX_ART.map(|bytes| cache.load(bytes)),
            cache,
        }
    }
}

fn enter_only(transition: Transition) -> Transition {
    transition.springs(SpringPair::new(Spring::new(0.2, 0.0), Spring::NONE))
}

fn body(kit: &Kit, value: impl Into<String>) -> El {
    text(value).font(kit.ty.ui).color(kit.c.text_base)
}

fn muted(kit: &Kit, value: impl Into<String>) -> El {
    text(value).font(kit.ty.ui).color(kit.c.text_muted)
}

fn medium(kit: &Kit, value: &str) -> El {
    text(value).font(kit.ty.ui_medium).color(kit.c.text_base)
}

fn section_header(kit: &Kit, title: &str) -> El {
    astryx::section(kit, title, None).pb(4.0)
}

fn art(image: Option<&Image>, width: f32, height: f32) -> El {
    let area = el().size(width, height);
    if let Some(image) = image {
        area.pixels_fit(image.pixels(), SurfaceFit::Fit)
    } else {
        area
    }
}

/// The launcher is busy: a game runs, an ISO is being prepared, or the source is loading.
fn busy(app: &App) -> bool {
    app.playing || app.preparing || app.loading
}

/// A press handler from a plain state change.
fn press(f: impl Fn(&mut App) + 'static) -> ui::Handler<App> {
    Box::new(move |app: &mut App, _| f(app))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonVariant {
    Contrast,
    Neutral,
    GhostMuted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlSize {
    Regular,
    Large,
}

#[allow(clippy::too_many_arguments)]
fn rama_button(
    kit: &Kit,
    key: impl Into<String>,
    label: impl Into<String>,
    glyph: Option<&'static Icon>,
    variant: ButtonVariant,
    size: ControlSize,
    disabled: bool,
    on_press: ui::Press<App>,
) -> El {
    let astryx_variant = match variant {
        ButtonVariant::Contrast => ui::Variant::Primary,
        ButtonVariant::Neutral => ui::Variant::Secondary,
        ButtonVariant::GhostMuted => ui::Variant::Ghost,
    };
    let astryx_size = match size {
        ControlSize::Regular => ui::Size::Regular,
        ControlSize::Large => ui::Size::Large,
    };
    ui::button(kit, key, label, glyph, astryx_variant, astryx_size, disabled, on_press)
}

/// A toolbar action; `None` disables it.
fn action(
    kit: &Kit,
    key: &str,
    label: &str,
    glyph: &'static Icon,
    on_press: ui::Press<App>,
    variant: ButtonVariant,
) -> El {
    let disabled = on_press.is_none();
    rama_button(kit, key, label, Some(glyph), variant, ControlSize::Large, disabled, on_press)
}

/// A destination in the title bar.
fn nav_button(kit: &Kit, key: &str, label: &str, glyph: &'static Icon, page: Page, variant: ButtonVariant) -> El {
    rama_button(
        kit,
        key,
        label,
        Some(glyph),
        variant,
        ControlSize::Regular,
        false,
        Some(press(move |app| app.go(page))),
    )
}

fn caption(
    kit: &Kit,
    key: &str,
    label: &str,
    glyph: &'static Icon,
    neutral: bool,
    danger: bool,
    on_press: impl Fn(&mut App, &mut rune::Tx) + 'static,
) -> El {
    ui::icon_button(kit, key, label, glyph, neutral, danger, ui::Size::Regular, on_press)
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    let kit = ui::theme();
    let mut overlays = Vec::new();
    let assets = app.assets.as_ref();
    let brand = row()
        .gap(8.0)
        .center_y()
        .window_drag()
        .child(art(assets.map(|a| &a.icon), 26.0, 26.0))
        .child(text("RamaPort").font(kit.subheading).color(kit.c.text_strong))
        .child(muted(kit, concat!("v", env!("CARGO_PKG_VERSION"))));
    let nav = (app.page != Page::Welcome).then(|| {
        let tabs = [
            ("Garage", "garage", &icons::FLAG, Page::Garage),
            ("Settings", "settings", &icons::SETTINGS, Page::Settings),
            ("Controls", "controls", &icons::GAMEPAD, Page::Controls),
            ("Saves", "saves", &icons::SAVE, Page::Saves),
            ("Trophies", "trophies", &icons::TROPHY, Page::Trophies),
        ];
        row().key("navigation").gap(4.0).children(tabs.into_iter().map(|(label, key, glyph, page)| {
            let variant = if app.page == page { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted };
            nav_button(kit, key, label, glyph, page, variant)
        }))
    });
    // The window buttons are the launcher's own: Rune doesn't minimize a borderless window.
    let window_buttons = vec![
        caption(kit, "buy-coffee", "Buy Me a Coffee", &icons::COFFEE, false, false, |app: &mut App, _| {
            app.open_coffee()
        }),
        caption(kit, "minimize", "Minimize", &icons::MINUS, true, false, |_: &mut App, tx| tx.minimize()),
        caption(kit, "close", "Close", &icons::CLOSE, true, true, |_: &mut App, tx| tx.close_window()),
    ];
    let header = astryx::title_bar::<App>(
        kit,
        brand,
        nav,
        window_buttons,
        WindowButtons { minimize: false, maximize: false, close: false },
    )
    .key("header");
    let page = match app.page {
        Page::Welcome => welcome(app, kit),
        Page::Garage => garage(app, kit),
        Page::Saves => saves(app, kit),
        Page::Settings => settings(app, kit, &mut overlays),
        Page::Controls => controls(app, kit, &mut overlays),
        Page::Trophies => trophies(app, kit),
    };
    let mut shell = col()
        .key("shell")
        .w_full()
        .h_full()
        .fill(kit.c.page)
        .items_stretch()
        .child(header)
        .child(page);
    if app.page != Page::Welcome {
        shell = shell.child(footer(app, kit));
    }
    if let Some(notice) = &app.toast {
        let footer_clearance = if app.page == Page::Welcome { 0.0 } else { FOOTER_HEIGHT };
        overlays.push(astryx::toast_stack_above(vec![toast_card(kit, notice)], footer_clearance));
    }
    astryx::root(shell, overlays)
}

fn toast_card(kit: &Kit, notice: &ToastNotice) -> El {
    let id = notice.id;
    let tone = if notice.error { Tone::Error } else { Tone::Success };
    astryx::Toast::new(&format!("toast-{id}"), tone, notice.detail.clone().unwrap_or_default())
        .title(notice.title.clone())
        .on_close(kit, move |app: &mut App| {
            if app.toast.as_ref().is_some_and(|t| t.id == id) {
                app.toast = None;
            }
        })
        .build(kit)
        .transition(Transition::move_edge(Edge::Bottom))
        .motion(Spring::new(0.28, 0.0))
}

fn source_actions(app: &App, kit: &Kit) -> El {
    let active = !busy(app);
    row()
        .gap(8.0)
        .center_y()
        .child(action(
            kit,
            "pick-iso",
            "Choose ISO…",
            &icons::PACKAGE,
            active.then(|| press(|app| app.pick_iso())),
            ButtonVariant::Contrast,
        ))
        .child(action(
            kit,
            "pick-folder",
            "Choose Folder…",
            &icons::FOLDER,
            active.then(|| press(|app| app.pick_folder())),
            ButtonVariant::Neutral,
        ))
}

fn welcome(app: &App, kit: &Kit) -> El {
    if app.loading {
        let label = if app.status.is_empty() { "Loading Cars: Race-O-Rama…" } else { &app.status };
        return col()
            .key("welcome-page")
            .grow(1.0)
            .min_h(0.0)
            .center()
            .gap(14.0)
            .child(ui::loader(kit, "welcome-loader", 28.0))
            .child(muted(kit, label));
    }
    astryx::empty_page(
        kit,
        "welcome-page",
        &icons::PACKAGE,
        "Choose Your Game Source",
        "Select a decrypted PS3 ISO or the folder containing it.",
        Some(source_actions(app, kit).mt(8.0)),
    )
}

fn garage(app: &App, kit: &Kit) -> El {
    let page = el()
        .key("garage-page")
        .grow(1.0)
        .min_h(0.0)
        .fill(kit.c.bg_base)
        .transition(Transition::none());
    let Some(cover) = app.cover.as_ref() else {
        return page;
    };
    let stage = el()
        .key("garage-backdrop-stage")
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
        );
    page.child(stage)
}

fn footer(app: &App, kit: &Kit) -> El {
    let status = col()
        .min_w(0.0)
        .gap(3.0)
        .child(body(kit, &app.status).color(if app.error { kit.c.danger.fg } else { kit.c.text_base }))
        .child(
            text(format!(
                "{}  ·  {}  ·  {}  ·  D3D12",
                SIZES.iter().find(|c| c.0 == app.settings.size).map_or(app.settings.size.as_str(), |c| c.1),
                app.settings.rate,
                app.settings.mode
            ))
            .font(kit.ty.small)
            .color(kit.c.text_muted),
        );
    let play_action = if app.playing {
        let label = if app.stopping { "Stopping…" } else { "Stop" };
        ui::button(
            kit,
            "footer-play-action",
            label,
            Some(&icons::STOP),
            ui::Variant::Destructive,
            ui::Size::Large,
            false,
            (!app.stopping).then(|| press(|app| app.stop_game())),
        )
    } else {
        action(
            kit,
            "footer-play-action",
            "Play",
            &icons::PLAY,
            (!busy(app)).then(|| press(|app| app.launch_game())),
            ButtonVariant::Contrast,
        )
    }
    .w(124.0)
    .transition(Transition::none());
    astryx::status_bar(kit, status, vec![play_action]).key("footer").min_h(FOOTER_HEIGHT)
}

/// The footer's height, which toasts keep clear of.
const FOOTER_HEIGHT: f32 = 64.0;

/// A select whose open menu is `app.menu`; choosing marks the settings unsaved.
#[allow(clippy::too_many_arguments)]
fn selection(
    key: &str,
    title: &str,
    current: &str,
    labels: Vec<String>,
    width: f32,
    placement: Placement,
    app: &App,
    kit: &Kit,
    overlays: &mut Vec<El>,
    choose: impl Fn(&mut Settings, &str) + Clone + 'static,
) -> El {
    let toggle = key.to_owned();
    let min_menu_w = if matches!(key, "render-resolution" | "internal-resolution" | "texture-filtering") {
        215.0
    } else {
        width.max(160.0)
    };
    ui::select(
        kit,
        key,
        title,
        current,
        &labels,
        width,
        min_menu_w,
        placement,
        busy(app),
        app.menu.as_deref() == Some(key),
        move |app: &mut App| {
            app.menu = (app.menu.as_ref() != Some(&toggle)).then(|| toggle.clone());
        },
        |app: &mut App| app.menu = None,
        move |app: &mut App, label, _| {
            app.menu = None;
            choose(&mut app.settings, label);
            app.dirty();
        },
        overlays,
    )
}

fn page_frame(kit: &Kit, key: &str, title: &str, subtitle: &str, actions: El) -> El {
    col()
        .key(key.to_owned())
        .grow(1.0)
        .min_h(0.0)
        .fill(kit.c.page)
        .items_stretch()
        .gap(16.0)
        .px(astryx::layout::PAGE_INSET)
        .pt(20.0)
        .transition(enter_only(Transition::offset(0.0, 8.0).combined(Transition::opacity())))
        .child(astryx::page_header(kit, title, subtitle, vec![actions]))
}

fn setting_row(kit: &Kit, label: &str, control: El) -> El {
    astryx::field_row(kit, label, "", control).key(format!("row-{label}"))
}

fn toggle_switch(
    kit: &Kit,
    key: &str,
    label: &str,
    checked: bool,
    active: bool,
    flip: fn(&mut Settings),
) -> El {
    ui::switch(kit, key, label, checked, !active, move |app: &mut App, _| {
        flip(&mut app.settings);
        app.dirty();
    })
}

/// A graphics preset: resolution, internal scale, filtering and shadows.
#[derive(Clone, Copy)]
struct Preset {
    name: &'static str,
    rate: &'static str,
    size: &'static str,
    scale: &'static str,
    aniso: &'static str,
    shadows: bool,
}

const PRESETS: [(&str, Preset); 4] = [
    ("preset-handheld", Preset { name: "Handheld (720p)", rate: "60 FPS", size: "1280x720", scale: "1", aniso: "4", shadows: false }),
    ("preset-balanced", Preset { name: "Balanced (1080p)", rate: "60 FPS", size: "1920x1080", scale: "auto", aniso: "16", shadows: true }),
    ("preset-high-refresh", Preset { name: "High Refresh (1440p)", rate: "120 FPS", size: "2560x1440", scale: "2", aniso: "16", shadows: true }),
    ("preset-ultra", Preset { name: "Ultra (4K)", rate: "60 FPS", size: "3840x2160", scale: "3", aniso: "16", shadows: true }),
];

fn preset_button(kit: &Kit, key: &str, preset: Preset, active: bool) -> El {
    rama_button(
        kit,
        key,
        preset.name,
        None,
        ButtonVariant::Neutral,
        ControlSize::Regular,
        !active,
        active.then(|| {
            press(move |app| {
                let s = &mut app.settings;
                s.size = preset.size.to_owned();
                s.render_scale = preset.scale.to_owned();
                s.aniso = preset.aniso.to_owned();
                s.shadows = preset.shadows;
                s.mipmaps = true;
                s.anti_aliasing = true;
                s.sharpening = true;
                s.rate = preset.rate.to_owned();
                app.dirty();
            })
        }),
    )
}

fn labels(items: &[(&str, &str)]) -> Vec<String> {
    items.iter().map(|(_, label)| (*label).to_owned()).collect()
}

fn label_of<'a>(items: &'a [(&str, &'a str)], key: &str, fallback: &'a str) -> &'a str {
    items.iter().find(|(k, _)| *k == key).map_or(fallback, |(_, label)| label)
}

fn key_of(items: &[(&str, &str)], label: &str) -> Option<String> {
    items.iter().find(|(_, l)| *l == label).map(|(k, _)| (*k).to_owned())
}

fn settings(app: &App, kit: &Kit, overlays: &mut Vec<El>) -> El {
    let cfg = &app.settings;
    let active = !busy(app);
    let owned = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();

    let group_tabs = [SettingsTab::Graphics, SettingsTab::Gameplay, SettingsTab::System];
    let tab_items = vec![Tab::new("Display & Graphics"), Tab::new("Gameplay & Audio"), Tab::new("Source & System")];
    let current_tab = group_tabs.iter().position(|tab| *tab == app.settings_tab).unwrap_or(0);
    let tab_bar = astryx::tabs(kit, "settings-group-tabs", "Settings groups", tab_items, current_tab, move |app: &mut App, i| {
        app.settings_tab = group_tabs[i];
        app.menu = None;
    });

    let content = match app.settings_tab {
        SettingsTab::Graphics => {
            let mode = selection("display-mode", "Display Mode", &cfg.mode, owned(MODES), 188.0, Placement::BottomEnd, app, kit, overlays, |s, v| {
                s.mode = v.to_owned()
            });
            let size = selection(
                "render-resolution",
                "Render Resolution",
                label_of(SIZES, &cfg.size, &cfg.size),
                labels(SIZES),
                188.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(SIZES, v) {
                        s.size = k;
                    }
                },
            );
            let rate = selection("frame-limit", "Frame Rate Limit", &cfg.rate, owned(RATES), 188.0, Placement::BottomEnd, app, kit, overlays, |s, v| {
                s.rate = v.to_owned()
            });
            let scale = selection(
                "internal-resolution",
                "Internal Resolution",
                label_of(RENDER_SCALES, &cfg.render_scale, "Auto"),
                labels(RENDER_SCALES),
                172.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(RENDER_SCALES, v) {
                        s.render_scale = k;
                    }
                },
            );
            let aniso = selection(
                "texture-filtering",
                "Texture Filtering",
                label_of(ANISO_MODES, &cfg.aniso, "16× Anisotropic"),
                labels(ANISO_MODES),
                172.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(ANISO_MODES, v) {
                        s.aniso = k;
                    }
                },
            );
            let mut gpu_options: Vec<(String, String)> = vec![("auto".to_owned(), "Auto".to_owned())];
            for (id, name) in &app.gpus {
                gpu_options.push((id.clone(), format!("#{id}: {name}")));
            }
            let gpu_current = gpu_options
                .iter()
                .find(|(id, _)| id == &cfg.gpu_id)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| format!("#{}", cfg.gpu_id));
            let gpu_labels: Vec<String> = gpu_options.iter().map(|(_, l)| l.clone()).collect();
            let gpu_map = gpu_options.clone();
            let gpu = selection(
                "gpu-adapter",
                "GPU Adapter",
                &gpu_current,
                gpu_labels,
                172.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                move |s, v| {
                    if let Some((id, _)) = gpu_map.iter().find(|(_, l)| l == v) {
                        s.gpu_id = id.clone();
                    }
                },
            );
            let mut mon_options: Vec<(String, String)> = vec![(String::new(), "Primary Display".to_owned())];
            for (id, label) in &app.monitors {
                mon_options.push((id.clone(), label.clone()));
            }
            let mon_current = mon_options
                .iter()
                .find(|(id, _)| id == &cfg.monitor)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| format!("Display {}", cfg.monitor));
            let mon_labels: Vec<String> = mon_options.iter().map(|(_, l)| l.clone()).collect();
            let mon_map = mon_options.clone();
            let monitor = selection(
                "display-monitor",
                "Monitor",
                &mon_current,
                mon_labels,
                188.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                move |s, v| {
                    if let Some((id, _)) = mon_map.iter().find(|(_, l)| l == v) {
                        s.monitor = id.clone();
                    }
                },
            );
            let presets = astryx::action_card(
                kit,
                "presets",
                "Quick Presets",
                "",
                PRESETS.iter().map(|(key, preset)| preset_button(kit, key, *preset, active)).collect(),
            );
            let left = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(section_header(kit, "Display"))
                .child(setting_row(kit, "Display Mode", mode))
                .child(setting_row(kit, "Render Resolution", size))
                .child(setting_row(kit, "Frame Rate Limit", rate))
                .child(setting_row(kit, "Monitor", monitor))
                .child(setting_row(
                    kit,
                    "Vertical Sync (VSync)",
                    toggle_switch(kit, "vsync", "Vertical Sync (VSync)", cfg.vsync, active, |s| s.vsync = !s.vsync),
                ));
            let right = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(section_header(kit, "Rendering Quality"))
                .child(setting_row(kit, "Internal Resolution", scale))
                .child(setting_row(kit, "Texture Filtering", aniso))
                .child(setting_row(kit, "GPU Adapter", gpu))
                .child(setting_row(
                    kit,
                    "Anti-Aliasing",
                    toggle_switch(kit, "anti-aliasing", "Anti-Aliasing", cfg.anti_aliasing, active, |s| s.anti_aliasing = !s.anti_aliasing),
                ))
                .child(setting_row(
                    kit,
                    "Sharpening",
                    toggle_switch(kit, "sharpening", "Sharpening", cfg.sharpening, active, |s| s.sharpening = !s.sharpening),
                ))
                .child(setting_row(
                    kit,
                    "Dynamic Shadows",
                    toggle_switch(kit, "shadows", "Dynamic Shadows", cfg.shadows, active, |s| s.shadows = !s.shadows),
                ))
                .child(setting_row(
                    kit,
                    "Force High LOD",
                    toggle_switch(kit, "high-lod", "Force High LOD", cfg.high_lod, active, |s| s.high_lod = !s.high_lod),
                ))
                .child(setting_row(
                    kit,
                    "Depth Blur",
                    toggle_switch(kit, "depth-blur", "Depth Blur", cfg.depth_blur, active, |s| s.depth_blur = !s.depth_blur),
                ))
                .child(setting_row(
                    kit,
                    "Texture Mipmaps",
                    toggle_switch(kit, "mipmaps", "Texture Mipmaps", cfg.mipmaps, active, |s| s.mipmaps = !s.mipmaps),
                ));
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
                        .child(left.key("graphics-left"))
                        .child(ui::v_divider(kit).key("graphics-col-divider"))
                        .child(right.key("graphics-right")),
                )
        }
        SettingsTab::Gameplay => {
            let fov = selection(
                "fov-scale",
                "Camera FOV",
                label_of(FOV_SCALES, &cfg.fov, "100% (Default)"),
                labels(FOV_SCALES),
                172.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(FOV_SCALES, v) {
                        s.fov = k;
                    }
                },
            );
            let uw_hud = selection(
                "uw-hud",
                "Ultrawide HUD",
                label_of(UW_HUD_MODES, &cfg.uw_hud, "Edges (Default)"),
                labels(UW_HUD_MODES),
                172.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(UW_HUD_MODES, v) {
                        s.uw_hud = k;
                    }
                },
            );
            let language = selection("language", "Language", &cfg.language, owned(LANGUAGES), 172.0, Placement::BottomEnd, app, kit, overlays, |s, v| {
                s.language = v.to_owned()
            });
            let slideshow = selection(
                "backdrop-slideshow",
                "Backdrop Slideshow",
                label_of(SLIDESHOW_INTERVALS, &cfg.slideshow_secs, "4 Seconds"),
                labels(SLIDESHOW_INTERVALS),
                172.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(SLIDESHOW_INTERVALS, v) {
                        s.slideshow_secs = k;
                    }
                },
            );
            let vib_labels: Vec<String> = (0..=100).step_by(10).map(|v| format!("{v}%")).collect();
            let vibration = selection(
                "vibration",
                "Controller Vibration",
                &format!("{}%", cfg.vibration),
                vib_labels,
                112.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Ok(n) = v.trim_end_matches('%').parse::<u32>() {
                        s.vibration = n.min(100);
                    }
                },
            );
            let buttons = selection(
                "button-icons",
                "Button Icons",
                label_of(BUTTON_ICONS, &cfg.glyph_style, "Auto"),
                labels(BUTTON_ICONS),
                112.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Some(k) = key_of(BUTTON_ICONS, v) {
                        s.glyph_style = k;
                    }
                },
            );
            let vol_labels: Vec<String> = (0..=200).step_by(5).map(|v| format!("{v}%")).collect();
            let volume = selection(
                "volume",
                "Master Volume",
                &format!("{}%", cfg.volume),
                vol_labels,
                112.0,
                Placement::BottomEnd,
                app,
                kit,
                overlays,
                |s, v| {
                    if let Ok(n) = v.trim_end_matches('%').parse::<u32>() {
                        s.volume = n.min(200);
                    }
                },
            );
            let left = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(section_header(kit, "Camera & HUD"))
                .child(setting_row(kit, "Camera FOV", fov))
                .child(setting_row(kit, "Ultrawide HUD", uw_hud))
                .child(setting_row(
                    kit,
                    "Skip Intro Logos",
                    toggle_switch(kit, "skip-intro", "Skip Intro Logos", cfg.skip_intro, active, |s| s.skip_intro = !s.skip_intro),
                ))
                .child(setting_row(
                    kit,
                    "Show Frame Rate (F1)",
                    toggle_switch(kit, "show-fps", "Show Frame Rate (F1)", cfg.perf_hud, active, |s| s.perf_hud = !s.perf_hud),
                ))
                .child(setting_row(kit, "Language", language))
                .child(setting_row(kit, "Backdrop Slideshow", slideshow));
            let right = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(section_header(kit, "Controller & Audio"))
                .child(setting_row(kit, "Controller Vibration", vibration))
                .child(setting_row(kit, "Button Icons", buttons))
                .child(setting_row(kit, "Master Volume", volume))
                .child(setting_row(
                    kit,
                    "Keyboard & Mouse Input",
                    toggle_switch(kit, "kbm-input", "Keyboard & Mouse Input", cfg.kbm_input, active, |s| s.kbm_input = !s.kbm_input),
                ))
                .child(setting_row(
                    kit,
                    "Merge Controllers on Port 1",
                    toggle_switch(kit, "merge-p0", "Merge Controllers on Port 1", cfg.merge_port0, active, |s| {
                        s.merge_port0 = !s.merge_port0
                    }),
                ));
            row()
                .key("settings-gameplay-content")
                .w_full()
                .gap(24.0)
                .child(left.key("gameplay-left"))
                .child(ui::v_divider(kit).key("gameplay-col-divider"))
                .child(right.key("gameplay-right"))
        }
        SettingsTab::System => {
            let identity = app.source_identity().map(|identity| muted(kit, identity).key("game-identity"));
            let source = ui::text_input(
                kit,
                "game-source",
                &app.source_edit,
                "Game Source",
                "Choose a decrypted PS3 ISO or the folder containing PS3_GAME",
                !active,
                |app: &mut App| &mut app.source_edit,
                |app: &mut App, _| app.dirty(),
            )
            .grow(1.0)
            .min_w(0.0);
            let source_card = astryx::card(
                kit,
                "source",
                col()
                    .w_full()
                    .gap(8.0)
                    .padding(4.0)
                    .child(row().justify_between().center_y().child(medium(kit, "Game Source")).children(identity))
                    .child(row().center_y().gap(8.0).child(source).child(source_actions(app, kit))),
            );

            let (update_title, update_detail, download_target) = if app.installing_update {
                (
                    "Downloading & Installing Update…".to_owned(),
                    "RamaPort will close, extract the new version, and restart automatically.".to_owned(),
                    None,
                )
            } else if app.checking_update {
                (
                    "Checking GitHub Releases…".to_owned(),
                    format!("Installed version: v{}", env!("CARGO_PKG_VERSION")),
                    None,
                )
            } else {
                match &app.update_info {
                    Some(Ok(info)) if info.available => (
                        format!("New Release Available: {}", info.tag),
                        format!("{}  ·  Installed: v{}", info.title, env!("CARGO_PKG_VERSION")),
                        Some((info.asset_url.clone(), info.url.clone())),
                    ),
                    Some(Ok(info)) => (
                        format!("RamaPort is Up to Date (v{})", env!("CARGO_PKG_VERSION")),
                        format!("Latest GitHub Release: {} ({})", info.tag, info.title),
                        None,
                    ),
                    Some(Err(err)) => (
                        format!("RamaPort v{}", env!("CARGO_PKG_VERSION")),
                        err.clone(),
                        None,
                    ),
                    None => (
                        format!("Installed Version: v{}", env!("CARGO_PKG_VERSION")),
                        "Check GitHub Releases for new RamaPort updates.".to_owned(),
                        None,
                    ),
                }
            };
            let mut update_actions = row().gap(8.0).center_y();
            if let Some((asset_url, fallback_url)) = download_target {
                update_actions = update_actions.child(action(
                    kit,
                    "download-update",
                    "Update Now",
                    &icons::UPLOAD,
                    (!busy(app) && !app.installing_update)
                        .then(|| press(move |app| app.install_update(asset_url.clone(), fallback_url.clone()))),
                    ButtonVariant::Contrast,
                ));
            }
            update_actions = update_actions.child(action(
                kit,
                "check-update",
                if app.checking_update { "Checking…" } else { "Check for Updates" },
                &icons::RESET,
                (!app.checking_update && !app.installing_update)
                    .then(|| press(|app| app.check_for_updates(true))),
                ButtonVariant::Neutral,
            ));
            let update_card = astryx::action_card(kit, "update", &update_title, &update_detail, vec![update_actions]);

            let saves_card = astryx::action_card(
                kit,
                "savedata",
                "Save Data",
                "Browse or back up your Cars: Race-O-Rama save slots for the selected game region.",
                vec![action(
                    kit,
                    "open-saves",
                    "Open Save Folder",
                    &icons::FOLDER,
                    Some(press(|_| crate::open_in_shell(&crate::savedata_dir()))),
                    ButtonVariant::Neutral,
                )],
            );

            let diag_card = astryx::action_card(
                kit,
                "diagnostics",
                "Diagnostics & Shader Cache",
                "Open game.log for troubleshooting or clear the compiled D3D12 shader cache.",
                vec![
                    action(kit, "open-log", "Open Log", &icons::FOLDER, Some(press(|app| app.open_log())), ButtonVariant::Neutral),
                    action(
                        kit,
                        "clear-shaders",
                        "Clear Shader Cache",
                        &icons::RESET,
                        active.then(|| press(|app| app.clear_shader_cache())),
                        ButtonVariant::Neutral,
                    ),
                ],
            );

            let support_card = astryx::action_card(
                kit,
                "support",
                "Support RamaPort",
                "Enjoying Cars: Race-O-Rama on PC? Support ongoing development and updates.",
                vec![action(
                    kit,
                    "support-coffee",
                    "Buy Me a Coffee",
                    &icons::COFFEE,
                    Some(press(|app| app.open_coffee())),
                    ButtonVariant::Neutral,
                )],
            );

            col()
                .key("settings-system-content")
                .w_full()
                .gap(12.0)
                .child(source_card.key("source-card"))
                .child(update_card.key("update-card"))
                .child(saves_card.key("saves-card"))
                .child(diag_card.key("diag-card"))
                .child(support_card.key("support-card"))
        }
    };

    let scroll_key = match app.settings_tab {
        SettingsTab::Graphics => "settings-graphics-scroll",
        SettingsTab::Gameplay => "settings-gameplay-scroll",
        SettingsTab::System => "settings-system-scroll",
    };
    let header_actions = row()
        .gap(8.0)
        .child(action(
            kit,
            "reset-settings",
            "Restore Defaults",
            &icons::RESET,
            active.then(|| press(|app| app.reset_settings())),
            ButtonVariant::Neutral,
        ))
        .child(action(
            kit,
            "save-settings",
            "Save Settings",
            &icons::SAVE,
            active.then(|| press(|app| app.save_settings())),
            ButtonVariant::Contrast,
        ));
    page_frame(kit, "settings-page", "Settings", "", header_actions)
        .child(tab_bar)
        .child(
            scroll(kit, scroll_key, content.pb(12.0))
                .transition(enter_only(Transition::offset(0.0, 8.0).combined(Transition::opacity()))),
        )
}

fn scroll(kit: &Kit, key: &str, content: El) -> El {
    ui::scroll_area(kit, key, content)
}

fn control_columns(action: El, keyboard: El, playstation: El, xbox: El) -> El {
    row()
        .w_full()
        .center_y()
        .h(35.0)
        .gap(12.0)
        .px(10.0)
        .child(el().grow(1.0).min_w(0.0).child(action))
        .child(el().w(144.0).child(keyboard))
        .child(el().w(182.0).child(playstation))
        .child(el().w(182.0).child(xbox))
}

fn pad_cell(kit: &Kit, image: Option<&Image>, label: &str) -> El {
    row().gap(7.0).center_y().child(art(image, 21.0, 21.0)).child(body(kit, label))
}

fn controls(app: &App, kit: &Kit, overlays: &mut Vec<El>) -> El {
    let active = !busy(app);
    let assets = app.assets.as_ref();
    let actions = row()
        .gap(8.0)
        .child(action(
            kit,
            "reset-controls",
            "Restore Defaults",
            &icons::RESET,
            active.then(|| press(|app| app.reset_controls())),
            ButtonVariant::Neutral,
        ))
        .child(action(
            kit,
            "save-controls",
            "Save Controls",
            &icons::SAVE,
            active.then(|| press(|app| app.save_settings())),
            ButtonVariant::Contrast,
        ));
    let headings = control_columns(
        medium(kit, "Action"),
        medium(kit, "Keyboard"),
        medium(kit, "DualShock"),
        medium(kit, "Xbox Controller"),
    )
    .pr(24.0)
    .fill(kit.c.layer_01)
    .radius(kit.radius.sm);
    let key_options: Vec<String> = KEY_CHOICES.iter().map(|(k, _)| (*k).to_owned()).collect();
    let steer_select = |toggle_key: &'static str, title: &'static str, current: &str, right: bool, overlays: &mut Vec<El>| {
        let open = app.menu.as_deref() == Some(toggle_key);
        ui::select(
            kit,
            toggle_key,
            title,
            current,
            &key_options,
            132.0,
            132.0,
            Placement::BottomStart,
            !active,
            open,
            move |app: &mut App| {
                app.menu = (app.menu.as_deref() != Some(toggle_key)).then(|| toggle_key.to_owned());
            },
            |app: &mut App| app.menu = None,
            move |app: &mut App, chosen: &str, _| {
                app.remap_steer_key(right, chosen);
                app.menu = None;
            },
            overlays,
        )
    };
    let steer_left = control_columns(
        body(kit, "Steer Left"),
        steer_select("key-steer-l", "Steer Left", &app.settings.key_steer_left, false, overlays),
        pad_cell(kit, assets.map(|a| &a.dualshock_stick), "Left Stick"),
        pad_cell(kit, assets.map(|a| &a.xbox_stick), "Left Stick"),
    )
    .key("control-steer-l");
    let steer_right = control_columns(
        body(kit, "Steer Right"),
        steer_select("key-steer-r", "Steer Right", &app.settings.key_steer_right, true, overlays),
        pad_cell(kit, assets.map(|a| &a.dualshock_stick), "Left Stick"),
        pad_cell(kit, assets.map(|a| &a.xbox_stick), "Left Stick"),
    )
    .key("control-steer-r");
    let ds_options: Vec<String> = DUALSHOCK_LABELS.iter().map(|s| (*s).to_owned()).collect();
    let xb_options: Vec<String> = XBOX_LABELS.iter().map(|s| (*s).to_owned()).collect();
    let mut list = col().w_full().child(steer_left).child(steer_right);
    for (index, name) in PAD_ACTIONS.iter().enumerate() {
        let mapped = app.settings.pad_map[index].min(14);
        let dualshock = assets.map(|a| &a.dualshock[mapped]);
        let xbox_art = assets.map(|a| &a.xbox[mapped]);
        let k_toggle = format!("key-btn-{index}");
        let k_open = app.menu.as_deref() == Some(k_toggle.as_str());
        let k_tk = k_toggle.clone();
        let key_select = ui::select(
            kit,
            &k_toggle,
            name,
            &app.settings.key_map[index],
            &key_options,
            132.0,
            132.0,
            Placement::BottomStart,
            !active,
            k_open,
            move |app: &mut App| {
                app.menu = (app.menu.as_ref() != Some(&k_tk)).then(|| k_tk.clone());
            },
            |app: &mut App| app.menu = None,
            move |app: &mut App, chosen: &str, _| {
                app.remap_key(index, chosen);
                app.menu = None;
            },
            overlays,
        );
        let toggle_key = format!("pad-btn-{index}");
        let open = app.menu.as_deref() == Some(toggle_key.as_str());
        let tk = toggle_key.clone();
        let select = ui::select(
            kit,
            &toggle_key,
            name,
            DUALSHOCK_LABELS[mapped],
            &ds_options,
            142.0,
            142.0,
            Placement::BottomStart,
            !active,
            open,
            move |app: &mut App| {
                app.menu = (app.menu.as_ref() != Some(&tk)).then(|| tk.clone());
            },
            |app: &mut App| app.menu = None,
            move |app: &mut App, chosen: &str, _| {
                if let Some(target) = DUALSHOCK_LABELS.iter().position(|&l| l == chosen) {
                    app.remap_pad(index, target);
                }
                app.menu = None;
            },
            overlays,
        );
        let xb_toggle = format!("xbox-btn-{index}");
        let xb_open = app.menu.as_deref() == Some(xb_toggle.as_str());
        let xb_tk = xb_toggle.clone();
        let xb_select = ui::select(
            kit,
            &xb_toggle,
            name,
            XBOX_LABELS[mapped],
            &xb_options,
            142.0,
            142.0,
            Placement::BottomStart,
            !active,
            xb_open,
            move |app: &mut App| {
                app.menu = (app.menu.as_ref() != Some(&xb_tk)).then(|| xb_tk.clone());
            },
            |app: &mut App| app.menu = None,
            move |app: &mut App, chosen: &str, _| {
                if let Some(target) = XBOX_LABELS.iter().position(|&l| l == chosen) {
                    app.remap_pad(index, target);
                }
                app.menu = None;
            },
            overlays,
        );
        list = list.child(
            control_columns(
                body(kit, *name),
                key_select,
                row().gap(7.0).center_y().child(art(dualshock, 21.0, 21.0)).child(select),
                row().gap(7.0).center_y().child(art(xbox_art, 21.0, 21.0)).child(xb_select),
            )
            .key(format!("control-{index}")),
        );
    }
    page_frame(kit, "controls-page", "Controls", "", actions)
        .child(headings)
        .child(scroll(kit, "controls-scroll", list.pr(14.0)))
}

fn save_row(app: &App, kit: &Kit, slot: &SaveSlot) -> El {
    let label = if slot.id == "default" { "Use My Progress" } else { "Use Save" };
    let control = if app.settings.save_slot == slot.id {
        row()
            .key(format!("active-save-{}", slot.id))
            .center_y()
            .child(ui::active_badge(kit, "Active"))
            .transition(enter_only(Transition::scale(0.94).combined(Transition::opacity())))
    } else {
        let id = slot.id.clone();
        action(
            kit,
            &format!("use-save-{}", slot.id),
            label,
            &icons::CHECK,
            (!busy(app)).then(|| press(move |app| app.select_slot(&id))),
            ButtonVariant::Neutral,
        )
        .transition(enter_only(Transition::scale(0.94).combined(Transition::opacity())))
    };
    let for_export = slot.clone();
    let export = action(
        kit,
        &format!("export-save-{}", slot.id),
        "Export…",
        &icons::SAVE,
        (!busy(app)).then(|| press(move |app| app.export_save_slot(&for_export))),
        ButtonVariant::GhostMuted,
    );
    astryx::action_card(kit, &format!("save-row-{}", slot.id), &slot.label, &slot.detail, vec![export, control])
        .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
}

fn saves(app: &App, kit: &Kit) -> El {
    let mut list = col().w_full().gap(8.0);
    if let Some(slot) = app.slots.iter().find(|slot| slot.id == "default") {
        list = list.child(save_row(app, kit, slot));
    }
    let mut builtins = app.slots.iter().filter(|slot| slot.builtin).peekable();
    if builtins.peek().is_some() {
        list = list.child(astryx::section(kit, "Built-In Save", None).pt(12.0).key("saves-builtin"));
        for slot in builtins {
            list = list.child(save_row(app, kit, slot));
        }
    }
    let mut imported = app
        .slots
        .iter()
        .filter(|slot| slot.id != "default" && !slot.builtin)
        .peekable();
    if imported.peek().is_some() {
        list = list.child(astryx::section(kit, "Imported Saves", None).pt(12.0).key("saves-imported"));
        for slot in imported {
            list = list.child(save_row(app, kit, slot));
        }
    }
    page_frame(
        kit,
        "saves-page",
        "Saves",
        "",
        action(
            kit,
            "import-save",
            "Import Save…",
            &icons::UPLOAD,
            (!busy(app)).then(|| press(|app| app.import_save_folder())),
            ButtonVariant::Contrast,
        ),
    )
    .child(scroll(kit, "saves-scroll", list))
}

fn trophies(app: &App, kit: &Kit) -> El {
    const STATUS_WIDTH: f32 = 102.0;
    let summary = match &app.trophies {
        Some(Ok(rows)) => {
            let unlocked = rows.iter().filter(|t| app.unlocked_trophies.contains(&t.id)).count();
            format!("{unlocked} / {} Unlocked", rows.len())
        }
        _ => String::new(),
    };
    let mut summary_el = row().w(150.0).justify_end().center_y();
    if !summary.is_empty() {
        summary_el = summary_el.child(body(kit, summary).key("trophies-summary").transition(Transition::none()));
    }
    let active_slot = app
        .slots
        .iter()
        .find(|s| s.id == app.settings.save_slot)
        .map_or("Default Save", |s| s.label.as_str());
    let page = page_frame(kit, "trophies-page", "Trophies", active_slot, summary_el);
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
            .column(TableColumn::new("status", "Status").width(STATUS_WIDTH))
            .cell(move |app: &App, i, column| {
                let Some(t) = app.trophies.as_ref().and_then(|c| c.as_ref().ok()).and_then(|rows| rows.get(i)) else {
                    return Cell::text("");
                };
                let unlocked = app.unlocked_trophies.contains(&t.id);
                let k = ui::theme();
                // Each tier's own metal colour: data, not theme.
                let ink = rune::color::hex(t.tier.color_hex()).unwrap_or(k.c.text_base);
                match column {
                    "icon" => Cell::el(
                        match &t.icon {
                            Some(image) => art(Some(image), 36.0, 36.0),
                            // A game without trophy art gets the tier's trophy glyph.
                            None => el()
                                .size(36.0, 36.0)
                                .center()
                                .radius(k.radius.md)
                                .fill(k.c.layer_02)
                                .child(rune::icon(&icons::TROPHY, 18.0).color(ink).a11y_hidden()),
                        }
                        .opacity(if unlocked { 1.0 } else { 0.5 }),
                    ),
                    "trophy" => Cell::el(col().min_w(0.0).gap(3.0).child(medium(k, &t.name)).child(muted(k, &t.detail).truncate())),
                    "tier" => Cell::el(body(k, t.tier.label()).color(ink)),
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
                    .transition(enter_only(Transition::offset(0.0, 8.0).combined(Transition::opacity()))),
            )
        }
        Some(Err(error)) => page
            .child(body(kit, "Could Not Load Trophies").color(kit.c.danger.fg))
            .child(muted(kit, error)),
        None => page.child(muted(kit, "Loading Trophies…")),
    }
}

/// Opens the Buy Me a Coffee page in the default browser.
pub fn open_coffee_page() -> Result<(), String> {
    crate::open_url(COFFEE_URL)
}
