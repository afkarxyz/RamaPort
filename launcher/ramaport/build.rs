fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        const ICON: &str = "../assets/ramaport-launcher.ico";
        println!("cargo:rerun-if-changed={ICON}");
        res.set_icon(ICON);
        res.set("ProductName", "RamaPort");
        res.set("FileDescription", "RamaPort — Cars: Race-O-Rama Native Launcher");
        res.set("OriginalFilename", "RamaPort.exe");
        res.compile().expect("embed RamaPort launcher resources");
    }
}
