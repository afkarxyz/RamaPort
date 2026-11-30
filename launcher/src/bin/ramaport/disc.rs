use crate::iso;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Usa,
    Europe,
}

impl Region {
    fn from_sfo(sfo: &[u8]) -> Option<Self> {
        match iso::title_id(sfo)? {
            b"BLUS30319" => Some(Self::Usa),
            b"BLES00620" => Some(Self::Europe),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Usa => "BLUS30319",
            Self::Europe => "BLES00620",
        }
    }

    pub fn save_name(self) -> &'static str {
        match self {
            Self::Usa => "BLUS30319-0",
            Self::Europe => "BLES00620-0",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Media {
    Iso(PathBuf),
    Folder(PathBuf),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Disc {
    pub region: Region,
    pub media: Media,
}

pub struct LaunchFiles {
    pub root: PathBuf,
    pub eboot: PathBuf,
    pub prx: PathBuf,
    pub iso: Option<PathBuf>,
}

const BINARIES: [(&str, &str); 2] = [("EBOOT.BIN", "EBOOT.elf"), ("CARS3.SPRX", "CARS3.prx")];

fn nonempty(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn is_elf(path: &Path) -> bool {
    let mut header = [0u8; 64];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .is_ok()
        && header.starts_with(b"\x7fELF")
}

impl Disc {
    pub fn open(path: &Path) -> Option<Self> {
        if super::is_iso_file(path) {
            let sfo = iso::read_file(path, "PS3_GAME/PARAM.SFO").ok()?;
            let region = Region::from_sfo(&sfo)?;
            for name in ["EBOOT.BIN", "CARS3.SPRX", "CARS3.P3R"] {
                let (_, size) = iso::locate_file(path, &format!("PS3_GAME/USRDIR/{name}")).ok()?;
                if size == 0 {
                    return None;
                }
            }
            return Some(Self {
                region,
                media: Media::Iso(path.to_owned()),
            });
        }
        let root = if path.join("PS3_GAME").is_dir() {
            path
        } else if path.file_name()?.to_str()?.eq_ignore_ascii_case("PS3_GAME") {
            path.parent()?
        } else {
            return None;
        };
        let game = root.join("PS3_GAME");
        let usr = game.join("USRDIR");
        if !nonempty(&usr.join("CARS3.P3R")) {
            return None;
        }
        let region = match fs::read(game.join("PARAM.SFO")) {
            Ok(sfo) => Region::from_sfo(&sfo)?,
            // Older prepared US folders could omit metadata. Raw inputs need
            // a disc ID so they can never populate the wrong region's cache.
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && BINARIES.iter().all(|(_, out)| is_elf(&usr.join(out))) =>
            {
                Region::Usa
            }
            Err(_) => return None,
        };
        BINARIES
            .iter()
            .all(|(raw, out)| nonempty(&usr.join(raw)) || is_elf(&usr.join(out)))
            .then(|| Self {
                region,
                media: Media::Folder(root.to_owned()),
            })
    }

    pub fn prepare(&self, cache: &Path, rpcs3: Option<&Path>) -> Result<LaunchFiles, String> {
        let cache = cache.join(self.region.id());
        let eboot = self.prepare_binary(&cache, rpcs3, BINARIES[0])?;
        let prx = self.prepare_binary(&cache, rpcs3, BINARIES[1])?;
        let (root, iso) = match &self.media {
            Media::Folder(root) => (root.clone(), None),
            Media::Iso(path) => (cache, Some(path.clone())),
        };
        Ok(LaunchFiles {
            root,
            iso,
            eboot,
            prx,
        })
    }

    fn prepare_binary(
        &self,
        cache: &Path,
        rpcs3: Option<&Path>,
        names: (&str, &str),
    ) -> Result<PathBuf, String> {
        let (input, output) = names;
        if let Media::Folder(root) = &self.media {
            let ready = root.join("PS3_GAME/USRDIR").join(output);
            if is_elf(&ready) {
                return Ok(ready);
            }
        }
        let cached = cache.join(output);
        if is_elf(&cached) {
            return Ok(cached);
        }
        let rpc = rpcs3.ok_or_else(|| format!("To prepare {input}, place RPCS3 in tools/rpcs3 beside RamaPort.exe, then click Play again."))?;
        fs::create_dir_all(cache)
            .map_err(|e| format!("Could not create the executable cache: {e}"))?;
        let tmp =
            tempfile::tempdir_in(cache).map_err(|e| format!("Could not stage {input}: {e}"))?;
        let src = tmp.path().join(input);
        match &self.media {
            Media::Folder(root) => {
                fs::copy(root.join("PS3_GAME/USRDIR").join(input), &src).map(|_| ())
            }
            Media::Iso(path) => iso::read_file(path, &format!("PS3_GAME/USRDIR/{input}"))
                .and_then(|bytes| fs::write(&src, bytes)),
        }
        .map_err(|e| format!("Could not read or stage {input}: {e}"))?;
        let mut cmd = Command::new(rpc);
        cmd.args(["--headless", "--decrypt"]).arg(&src);
        cmd.stdin(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        if let Some(dir) = rpc.parent() {
            cmd.current_dir(dir);
        }
        let status = cmd
            .status()
            .map_err(|e| format!("Could not run RPCS3 for {input}: {e}"))?;
        let ready = tmp.path().join(output);
        if !status.success() || !is_elf(&ready) {
            return Err(format!(
                "RPCS3 could not decrypt {input} for {} ({status}).",
                self.region.id()
            ));
        }
        // Publish only a finished ELF. Another launcher may finish first.
        if let Err(e) = fs::rename(ready, &cached)
            && !is_elf(&cached)
        {
            return Err(format!("Could not cache {output}: {e}"));
        }
        Ok(cached)
    }
}
