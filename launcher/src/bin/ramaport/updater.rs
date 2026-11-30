use std::path::Path;
use std::process::Command;

const REPO_API_LATEST: &str = "https://api.github.com/repos/afkarxyz/RamaPort/releases/latest";
const REPO_RELEASES_URL: &str = "https://github.com/afkarxyz/RamaPort/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub available: bool,
    pub tag: String,
    pub url: String,
    pub title: String,
    pub asset_url: String,
}

fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn is_newer(latest_tag: &str, current_version: &str) -> bool {
    match (parse_semver(latest_tag), parse_semver(current_version)) {
        (Some(latest), Some(cur)) => latest > cur,
        _ => latest_tag.trim().trim_start_matches(['v', 'V']) != current_version.trim(),
    }
}

pub fn check_update(current_version: &str) -> Result<UpdateInfo, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             $headers = @{{ 'User-Agent' = 'RamaPort/{current_version}'; 'Accept' = 'application/vnd.github+json' }}; \
             try {{ \
               $r = Invoke-RestMethod -Uri '{REPO_API_LATEST}' -Headers $headers -TimeoutSec 12; \
               $asset = ($r.assets | Where-Object {{ $_.name -match '\\.zip$' }} | Select-Object -First 1).browser_download_url; \
               if (-not $asset) {{ $asset = '' }}; \
               $name = if ($r.name) {{ $r.name }} else {{ $r.tag_name }}; \
               $url = if ($r.html_url) {{ $r.html_url }} else {{ '{REPO_RELEASES_URL}' }}; \
               Write-Output ('OK|' + $r.tag_name + '|' + $url + '|' + $name + '|' + $asset) \
             }} catch {{ \
               $code = 0; \
               if ($_.Exception.Response -and $_.Exception.Response.StatusCode) {{ $code = [int]$_.Exception.Response.StatusCode }}; \
               if ($code -eq 404) {{ Write-Output 'NONE' }} else {{ Write-Error $_.Exception.Message; exit 1 }} \
             }}"
        );

        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Could not check for updates: {e}"))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(if err.is_empty() {
                "Could not reach GitHub Releases.".to_owned()
            } else {
                err.lines().next().unwrap_or("Could not reach GitHub Releases.").to_owned()
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let line = line.trim();
            if line == "NONE" {
                return Err("No GitHub Releases published yet.".to_owned());
            }
            if let Some(rest) = line.strip_prefix("OK|") {
                let mut parts = rest.splitn(4, '|');
                let tag = parts.next().unwrap_or_default().trim().to_owned();
                let url = parts.next().unwrap_or(REPO_RELEASES_URL).trim().to_owned();
                let title = parts.next().unwrap_or(&tag).trim().to_owned();
                let asset_url = parts.next().unwrap_or_default().trim().to_owned();
                if tag.is_empty() {
                    return Err("Missing release tag from GitHub Releases.".to_owned());
                }
                return Ok(UpdateInfo {
                    available: is_newer(&tag, current_version),
                    tag,
                    url,
                    title,
                    asset_url,
                });
            }
        }
        Err("Unexpected response from GitHub Releases.".to_owned())
    }
    #[cfg(not(windows))]
    {
        let _ = current_version;
        Err("Update check is only supported on Windows.".to_owned())
    }
}

pub fn open_release_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://github.com/afkarxyz/RamaPort") {
        return Err("Refusing to open untrusted URL.".to_owned());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Could not open browser: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(format!("Release page: {url}"))
    }
}

pub fn install_update(asset_url: &str) -> Result<(), String> {
    if !asset_url.starts_with("https://github.com/afkarxyz/RamaPort/") {
        return Err("Refusing to download update from untrusted URL.".to_owned());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        let exe = std::env::current_exe()
            .map_err(|e| format!("Could not locate RamaPort.exe: {e}"))?;
        let install_dir = exe
            .parent()
            .ok_or_else(|| "Could not determine RamaPort install folder.".to_owned())?;
        let pid = std::process::id();

        let tmp = std::env::temp_dir().join("ramaport-update");
        let zip_path = tmp.join("release.zip");
        let extract_dir = tmp.join("extracted");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&extract_dir)
            .map_err(|e| format!("Could not create temp update folder: {e}"))?;

        let dl_script = format!(
            "$ErrorActionPreference = 'Stop'; \
             [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             Invoke-WebRequest -Uri '{}' -OutFile '{}' -Headers @{{ 'User-Agent' = 'RamaPort' }}; \
             Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
            escape_ps(asset_url),
            escape_ps(&zip_path.to_string_lossy()),
            escape_ps(&zip_path.to_string_lossy()),
            escape_ps(&extract_dir.to_string_lossy()),
        );
        let dl = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &dl_script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to download update: {e}"))?;
        if !dl.status.success() {
            let err = String::from_utf8_lossy(&dl.stderr).trim().to_owned();
            return Err(if err.is_empty() {
                "Failed to download or extract update archive.".to_owned()
            } else {
                err
            });
        }

        // Locate the folder containing RamaPort.exe inside the extracted zip.
        let source_root = find_extracted_root(&extract_dir).unwrap_or(extract_dir.clone());
        let swap_script = format!(
            "$ErrorActionPreference = 'SilentlyContinue'; \
             try {{ Wait-Process -Id {pid} -Timeout 15 }} catch {{}}; \
             Start-Sleep -Milliseconds 400; \
             $src = '{}'; $dst = '{}'; \
             if (Test-Path (Join-Path $src 'RamaPort.exe')) {{ Copy-Item -Force (Join-Path $src 'RamaPort.exe') (Join-Path $dst 'RamaPort.exe') }}; \
             $srcRt = Join-Path $src 'RamaPort.Runtime'; \
             $dstRt = Join-Path $dst 'RamaPort.Runtime'; \
             if (Test-Path $srcRt) {{ \
               New-Item -ItemType Directory -Force -Path $dstRt | Out-Null; \
               Get-ChildItem -Path $srcRt | Where-Object {{ $_.Name -notin @('gamedata', 'shadercache') }} | ForEach-Object {{ \
                 Copy-Item -Recurse -Force $_.FullName (Join-Path $dstRt $_.Name) \
               }} \
             }}; \
             Start-Process -FilePath (Join-Path $dst 'RamaPort.exe'); \
             Remove-Item -Recurse -Force '{}'",
            escape_ps(&source_root.to_string_lossy()),
            escape_ps(&install_dir.to_string_lossy()),
            escape_ps(&tmp.to_string_lossy()),
        );
        Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &swap_script])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to launch update installer: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("Auto-update is only supported on Windows.".to_owned())
    }
}

#[cfg(windows)]
fn escape_ps(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(windows)]
fn find_extracted_root(dir: &Path) -> Option<std::path::PathBuf> {
    if dir.join("RamaPort.exe").is_file() {
        return Some(dir.to_path_buf());
    }
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("RamaPort.exe").is_file() {
            return Some(p);
        }
    }
    None
}
