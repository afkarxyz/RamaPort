use rune::Icon;

macro_rules! icon {
    ($name:ident, $file:literal) => {
        pub static $name: Icon = Icon::svg(
            stringify!($name),
            include_str!(concat!("../../../assets/lucide/", $file)),
        );
    };
}

icon!(ALERT, "circle-alert.svg");
icon!(CHECK, "check.svg");
icon!(CHEVRON_DOWN, "chevron-down.svg");
icon!(CHEVRON_UP, "chevron-up.svg");
icon!(CLOSE, "x.svg");
icon!(FLAG, "flag.svg");
icon!(FOLDER, "folder-open.svg");
icon!(MINIMIZE, "minus.svg");
icon!(PACKAGE, "package.svg");
icon!(PLAY, "play.svg");
icon!(RESET, "rotate-ccw.svg");
icon!(SAVE, "save.svg");
icon!(SETTINGS, "sliders-horizontal.svg");

pub static STOP: Icon = Icon::svg(
    "STOP",
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="5" y="5" rx="2"/></svg>"#,
);
