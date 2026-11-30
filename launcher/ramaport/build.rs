fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        let ico = std::path::Path::new("../../out/ramaport.ico");
        if ico.exists() {
            res.set_icon(ico.to_str().unwrap_or(""));
        }
        res.set("ProductName", "RamaPort");
        res.set("FileDescription", "RamaPort — Cars: Race-O-Rama Native Launcher");
        res.set("OriginalFilename", "RamaPort.exe");
        let _ = res.compile();
    }
}
