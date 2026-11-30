use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::iso;

/// Curated English 1280x720 loading-screen artwork hashes inside `PS3_GAME/USRDIR/CARS3.P3R`
/// (excluding the legal-text screen and French duplicates).
const ENGLISH_BACKDROP_HASHES: &[(&str, u32)] = &[
    ("bg_01_blue_street.png", 0x8e0dfbc2),
    ("bg_02_chick_academy.png", 0x27f93c73),
    ("bg_03_purple_mcqueen.png", 0xa71e9dd4),
    ("bg_04_mater_rs.png", 0x410bbefc),
    ("bg_05_teal_doc_academy.png", 0xdaffdae0),
    ("bg_06_beach_sally_mcqueen.png", 0x74f3cdc9),
    ("bg_07_monster_canyon.png", 0xf410496f),
];

/// Returns PNG byte buffers for all available launcher backdrops (`PIC1.PNG` + the 7 English
/// 1280x720 artwork screens from `CARS3.P3R`). Decoded P3R screens are cached under `cache_dir`
/// so subsequent launches load instantly without re-reading the archive.
pub fn load_all_backdrops(source: &Path, is_iso: bool, cache_dir: &Path) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(ENGLISH_BACKDROP_HASHES.len() + 1);

    // 1. Always include PS3_GAME/PIC1.PNG if available.
    let pic1 = if is_iso {
        iso::read_file(source, "PS3_GAME/PIC1.PNG").ok()
    } else {
        let ps3_game = if source.join("PS3_GAME").is_dir() {
            source.join("PS3_GAME")
        } else {
            source.to_path_buf()
        };
        fs::read(ps3_game.join("PIC1.PNG")).ok()
    };
    if let Some(bytes) = pic1 {
        out.push(bytes);
    }

    // 2. Fast path: if all 7 extracted PNGs are already cached on disk, load them directly.
    let mut cached_all = true;
    let mut cached_pngs = Vec::with_capacity(ENGLISH_BACKDROP_HASHES.len());
    for (name, _) in ENGLISH_BACKDROP_HASHES {
        let p = cache_dir.join(name);
        if let Ok(bytes) = fs::read(&p)
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            cached_pngs.push(bytes);
        } else {
            cached_all = false;
            break;
        }
    }
    if cached_all && !cached_pngs.is_empty() {
        out.extend(cached_pngs);
        return out;
    }

    // 3. Extract from PS3_GAME/USRDIR/CARS3.P3R (either inside ISO or extracted folder).
    if let Ok(extracted) = extract_p3r_backdrops(source, is_iso, cache_dir) {
        out.extend(extracted);
    }

    out
}

fn open_p3r(source: &Path, is_iso: bool) -> io::Result<(File, u64)> {
    if is_iso {
        let (off, _size) = iso::locate_file(source, "PS3_GAME/USRDIR/CARS3.P3R")?;
        let f = File::open(source)?;
        Ok((f, off))
    } else {
        let candidates = [
            source.join("PS3_GAME").join("USRDIR").join("CARS3.P3R"),
            source.join("USRDIR").join("CARS3.P3R"),
            source.join("CARS3.P3R"),
        ];
        for p in candidates {
            if p.is_file() {
                return Ok((File::open(p)?, 0));
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "Missing CARS3.P3R"))
    }
}

fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn extract_p3r_backdrops(source: &Path, is_iso: bool, cache_dir: &Path) -> io::Result<Vec<Vec<u8>>> {
    let (mut f, base) = open_p3r(source, is_iso)?;
    f.seek(SeekFrom::Start(base))?;
    let mut hdr = [0u8; 20];
    f.read_exact(&mut hdr)?;
    let ver = read_u32_be(&hdr, 0);
    let count = read_u32_be(&hdr, 4) as usize;
    if ver != 3 || count == 0 || count > 200_000 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unexpected CARS3.P3R header",
        ));
    }

    let mut toc = vec![0u8; count * 12];
    f.read_exact(&mut toc)?;

    let _ = fs::create_dir_all(cache_dir);
    let mut results = Vec::with_capacity(ENGLISH_BACKDROP_HASHES.len());

    // Build lookup of hash -> offset for the curated English backdrops.
    for &(filename, wanted_hash) in ENGLISH_BACKDROP_HASHES {
        let cache_path = cache_dir.join(filename);
        if let Ok(bytes) = fs::read(&cache_path)
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            results.push(bytes);
            continue;
        }
        let mut found_off = None;
        for i in 0..count {
            let h = read_u32_be(&toc, i * 12 + 4);
            if h == wanted_hash {
                found_off = Some(read_u32_be(&toc, i * 12) as u64);
                break;
            }
        }
        let Some(off) = found_off else {
            continue;
        };
        if let Ok(png) = decode_dds_at(&mut f, base + off) {
            let _ = fs::write(&cache_path, &png);
            results.push(png);
        }
    }

    Ok(results)
}

/// Decodes a 1280x720 DXT5 DDS texture at `file_off` into a valid uncompressed RGB PNG.
fn decode_dds_at(f: &mut File, file_off: u64) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(file_off))?;
    let mut dds_hdr = [0u8; 128];
    f.read_exact(&mut dds_hdr)?;
    if &dds_hdr[0..4] != b"DDS " || &dds_hdr[84..88] != b"DXT5" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Not a DXT5 DDS texture",
        ));
    }
    let height = read_u32_le(&dds_hdr, 12) as usize;
    let width = read_u32_le(&dds_hdr, 16) as usize;
    if width == 0 || height == 0 || width > 4096 || height > 4096 || width % 4 != 0 || height % 4 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unsupported DDS dimensions",
        ));
    }

    let blocks_x = width / 4;
    let blocks_y = height / 4;
    let mut dxt = vec![0u8; blocks_x * blocks_y * 16];
    f.read_exact(&mut dxt)?;

    let mut rgb = vec![0u8; width * height * 3];
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            // DXT5 block = 8 bytes alpha (ignored for opaque backdrop) + 8 bytes DXT1 color.
            let b = &dxt[(by * blocks_x + bx) * 16 + 8..];
            let c0 = u16::from_le_bytes([b[0], b[1]]);
            let c1 = u16::from_le_bytes([b[2], b[3]]);
            let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);

            let r0 = (((c0 >> 11) & 0x1f) * 255 / 31) as u8;
            let g0 = (((c0 >> 5) & 0x3f) * 255 / 63) as u8;
            let b0 = ((c0 & 0x1f) * 255 / 31) as u8;
            let r1 = (((c1 >> 11) & 0x1f) * 255 / 31) as u8;
            let g1 = (((c1 >> 5) & 0x3f) * 255 / 63) as u8;
            let b1 = ((c1 & 0x1f) * 255 / 31) as u8;

            let mut pal = [[0u8; 3]; 4];
            pal[0] = [r0, g0, b0];
            pal[1] = [r1, g1, b1];
            pal[2] = [
                ((2 * r0 as u16 + r1 as u16 + 1) / 3) as u8,
                ((2 * g0 as u16 + g1 as u16 + 1) / 3) as u8,
                ((2 * b0 as u16 + b1 as u16 + 1) / 3) as u8,
            ];
            pal[3] = [
                ((r0 as u16 + 2 * r1 as u16 + 1) / 3) as u8,
                ((g0 as u16 + 2 * g1 as u16 + 1) / 3) as u8,
                ((b0 as u16 + 2 * b1 as u16 + 1) / 3) as u8,
            ];

            for py in 0..4 {
                let y = by * 4 + py;
                for px in 0..4 {
                    let x = bx * 4 + px;
                    let idx = ((bits >> (2 * (py * 4 + px))) & 3) as usize;
                    let dst = (y * width + x) * 3;
                    rgb[dst..dst + 3].copy_from_slice(&pal[idx]);
                }
            }
        }
    }

    Ok(encode_uncompressed_png(width as u32, height as u32, &rgb))
}

/// Encodes an 8-bit RGB buffer into a valid PNG using stored (uncompressed) zlib blocks.
/// Zero external dependencies and fast to decode in `rune::ImageCache`.
fn encode_uncompressed_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let row_bytes = width as usize * 3;
    let raw_len = height as usize * (1 + row_bytes);
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..height as usize {
        raw.push(0); // filter type 0 (None)
        raw.extend_from_slice(&rgb[y * row_bytes..(y + 1) * row_bytes]);
    }

    // Wrap `raw` in a valid zlib stream using uncompressed DEFLATE stored blocks (max 65535 B).
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no preset dict, FCHECK valid (0x7801 % 31 == 0)

    let mut pos = 0usize;
    while pos < raw.len() {
        let end = (pos + 65535).min(raw.len());
        let chunk = &raw[pos..end];
        let is_final = end == raw.len();
        zlib.push(if is_final { 1 } else { 0 });
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
        pos = end;
    }

    // Adler-32 checksum of `raw`
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in &raw {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // color type: Truecolor (RGB)
    ihdr[10] = 0; // compression
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // interlace
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(kind, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}
