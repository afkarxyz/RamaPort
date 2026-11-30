//! The launcher's own Lucide glyphs; the common ones come from `astryx::icons`.
use rune::Icon;

macro_rules! lucide {
    ($id:ident, $name:literal) => {
        pub static $id: Icon = Icon {
            name: $name,
            view: 24.0,
            body: include_str!(concat!("../../../assets/lucide/", $name, ".svg")),
        };
    };
}

lucide!(FLAG, "flag");
lucide!(SLIDERS, "sliders-horizontal");
lucide!(GAMEPAD, "gamepad-2");
lucide!(TROPHY, "trophy");
lucide!(FOLDER_OPEN, "folder-open");
lucide!(PACKAGE, "package");
lucide!(SAVE, "save");
lucide!(UPLOAD, "upload");
lucide!(CHECK, "check");
lucide!(LOCK, "lock");
