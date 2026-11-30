use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const SECTOR: u64 = 2048;

#[derive(Clone)]
pub struct IsoEntry {
    pub name: String,
    pub lba: u32,
    pub size: u32,
    pub is_dir: bool,
}

fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_dir_entries(f: &mut File, lba: u32, len: u32) -> io::Result<Vec<IsoEntry>> {
    f.seek(SeekFrom::Start(lba as u64 * SECTOR))?;
    let mut data = vec![0u8; len as usize];
    f.read_exact(&mut data)?;
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let rec_len = data[pos] as usize;
        if rec_len == 0 {
            pos = ((pos / 2048) + 1) * 2048;
            continue;
        }
        if pos + rec_len > data.len() || rec_len < 34 {
            break;
        }
        let elba = read_u32_le(&data, pos + 2);
        let elen = read_u32_le(&data, pos + 10);
        let flags = data[pos + 25];
        let nlen = data[pos + 32] as usize;
        if pos + 33 + nlen <= data.len() {
            let raw = &data[pos + 33..pos + 33 + nlen];
            if raw != [0] && raw != [1] {
                let s = String::from_utf8_lossy(raw);
                let name = s.split(';').next().unwrap_or("").to_owned();
                if !name.is_empty() {
                    out.push(IsoEntry {
                        name,
                        lba: elba,
                        size: elen,
                        is_dir: (flags & 2) != 0,
                    });
                }
            }
        }
        pos += rec_len;
    }
    Ok(out)
}

fn root_extent(f: &mut File) -> io::Result<(u32, u32)> {
    f.seek(SeekFrom::Start(0x8000))?;
    let mut pvd = [0u8; 2048];
    f.read_exact(&mut pvd)?;
    if &pvd[1..6] != b"CD001" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Not a valid ISO9660 image",
        ));
    }
    Ok((read_u32_le(&pvd, 158), read_u32_le(&pvd, 166)))
}

/// Locates a file (e.g. `PS3_GAME/USRDIR/CARS3.P3R`) inside a decrypted PS3 ISO,
/// returning `(byte_offset, byte_size)` without reading the file payload.
pub fn locate_file(iso_path: &Path, rel_path: &str) -> io::Result<(u64, u64)> {
    let mut f = File::open(iso_path)?;
    let (mut cur_lba, mut cur_len) = root_extent(&mut f)?;
    let parts: Vec<&str> = rel_path.split('/').filter(|p| !p.is_empty()).collect();
    for (idx, part) in parts.iter().enumerate() {
        let entries = read_dir_entries(&mut f, cur_lba, cur_len)?;
        let found = entries
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(part))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("Missing {rel_path}")))?;
        if idx + 1 == parts.len() {
            if found.is_dir {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Expected file"));
            }
            return Ok((found.lba as u64 * SECTOR, found.size as u64));
        }
        if !found.is_dir {
            return Err(io::Error::new(io::ErrorKind::NotFound, "Not a directory"));
        }
        cur_lba = found.lba;
        cur_len = found.size;
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "Empty path"))
}

/// Reads a single file (e.g. `PS3_GAME/PIC1.PNG`) directly from a decrypted PS3 ISO.
pub fn read_file(iso_path: &Path, rel_path: &str) -> io::Result<Vec<u8>> {
    let (off, size) = locate_file(iso_path, rel_path)?;
    let mut f = File::open(iso_path)?;
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; size as usize];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

/// Read the TITLE_ID entry from the PARAM.SFO index.
pub fn supported_title(sfo: &[u8]) -> bool {
    if sfo.len() < 20 || !sfo.starts_with(b"\x00PSF") {
        return false;
    }
    let keys = read_u32_le(sfo, 8) as usize;
    let values = read_u32_le(sfo, 12) as usize;
    let count = read_u32_le(sfo, 16) as usize;
    let Some(key_table) = sfo.get(keys..values) else { return false };
    let Some(index) = sfo.get(20..keys) else { return false };
    for entry in index.chunks_exact(16).take(count) {
        let key = u16::from_le_bytes([entry[0], entry[1]]) as usize;
        if key_table.get(key..).is_some_and(|k| k.starts_with(b"TITLE_ID\0")) {
            let offset = read_u32_le(entry, 12) as usize;
            let len = read_u32_le(entry, 4) as usize;
            let value = sfo.get(values..).and_then(|t| t.get(offset..)).and_then(|t| t.get(..len));
            return value.and_then(|v| v.split(|&b| b == 0).next()) == Some(b"BLUS30319");
        }
    }
    false
}

pub fn is_valid_ps3_iso(iso_path: &Path) -> bool {
    read_file(iso_path, "PS3_GAME/PARAM.SFO").is_ok_and(|sfo| supported_title(&sfo))
        && ["EBOOT.BIN", "CARS3.SPRX", "CARS3.P3R"].iter().all(|name| {
            locate_file(iso_path, &format!("PS3_GAME/USRDIR/{name}")).is_ok_and(|(_, n)| n > 0)
        })
}

/// Extracts `PS3_GAME/` (skipping `PS3_UPDATE`) into `dest_dir`, skipping already-extracted files.
pub fn extract_ps3_game(iso_path: &Path, dest_dir: &Path) -> io::Result<()> {
    let mut f = File::open(iso_path)?;
    let (rlba, rlen) = root_extent(&mut f)?;
    extract_dir(&mut f, rlba, rlen, dest_dir)
}

fn extract_dir(f: &mut File, lba: u32, len: u32, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    let mut chunk = vec![0u8; 4 * 1024 * 1024];
    for entry in read_dir_entries(f, lba, len)? {
        if entry.is_dir {
            if entry.name.eq_ignore_ascii_case("PS3_UPDATE") {
                continue;
            }
            extract_dir(f, entry.lba, entry.size, &dest.join(&entry.name))?;
        } else {
            let target = dest.join(&entry.name);
            if target
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == entry.size as u64)
            {
                continue;
            }
            f.seek(SeekFrom::Start(entry.lba as u64 * SECTOR))?;
            let mut out = File::create(&target)?;
            let mut rem = entry.size as usize;
            while rem > 0 {
                let n = rem.min(chunk.len());
                f.read_exact(&mut chunk[..n])?;
                io::Write::write_all(&mut out, &chunk[..n])?;
                rem -= n;
            }
        }
    }
    Ok(())
}
