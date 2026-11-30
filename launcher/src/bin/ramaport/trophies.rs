use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use rune::{Image, ImageCache};

use crate::iso;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Platinum,
    Gold,
    Silver,
    Bronze,
}

impl Tier {
    pub fn label(self) -> &'static str {
        match self {
            Tier::Platinum => "Platinum",
            Tier::Gold => "Gold",
            Tier::Silver => "Silver",
            Tier::Bronze => "Bronze",
        }
    }

    pub fn color_hex(self) -> &'static str {
        match self {
            Tier::Platinum => "#93C5FD",
            Tier::Gold => "#FBBF24",
            Tier::Silver => "#CBD5E1",
            Tier::Bronze => "#D97706",
        }
    }
}

#[derive(Clone)]
pub struct Trophy {
    pub id: u32,
    pub name: String,
    pub detail: String,
    pub tier: Tier,
    pub icon: Option<Image>,
}

fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_u64_be(buf: &[u8], off: usize) -> u64 {
    u64::from_be_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .trim()
        .to_owned()
}

fn extract_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

fn extract_tag_text<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&close)?;
    Some(&block[start..start + end])
}

/// Loads all trophies from `PS3_GAME/TROPDIR/NPWR00798_00/TROPHY.TRP` (ISO or folder).
pub fn load_catalog(
    source: &Path,
    is_iso: bool,
    cache: &Arc<ImageCache>,
) -> Result<Vec<Trophy>, String> {
    let raw = if is_iso {
        iso::read_file(source, "PS3_GAME/TROPDIR/NPWR00798_00/TROPHY.TRP")
            .map_err(|e| format!("Could not read TROPHY.TRP from ISO: {e}"))?
    } else {
        let candidates = [
            source.join("PS3_GAME/TROPDIR/NPWR00798_00/TROPHY.TRP"),
            source.join("TROPDIR/NPWR00798_00/TROPHY.TRP"),
        ];
        let path = candidates
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| "TROPHY.TRP not found in game folder.".to_owned())?;
        fs::read(&path).map_err(|e| format!("Could not read TROPHY.TRP: {e}"))?
    };

    if raw.len() < 64 || read_u32_be(&raw, 0) != 0xDCA2_4D00 {
        return Err("Invalid PS3 TROPHY.TRP header.".to_owned());
    }
    let count = read_u32_be(&raw, 16) as usize;
    let esize = read_u32_be(&raw, 20) as usize;
    if esize < 48 || 64 + count * esize > raw.len() {
        return Err("Truncated TROPHY.TRP entry table.".to_owned());
    }

    let mut files: HashMap<String, &[u8]> = HashMap::new();
    for i in 0..count {
        let base = 64 + i * esize;
        let name_bytes = &raw[base..base + 32];
        let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(32);
        let name = String::from_utf8_lossy(&name_bytes[..nul]).into_owned();
        let off = read_u64_be(&raw, base + 32) as usize;
        let sz = read_u64_be(&raw, base + 40) as usize;
        if off.checked_add(sz).is_some_and(|end| end <= raw.len()) {
            files.insert(name, &raw[off..off + sz]);
        }
    }

    let conf_xml = files
        .get("TROPCONF.SFM")
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .ok_or_else(|| "Missing TROPCONF.SFM inside TROPHY.TRP.".to_owned())?;
    let text_xml = files
        .get("TROP.SFM")
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();

    // Parse tiers from TROPCONF.SFM: <trophy id="000" hidden="no" ttype="P" pid="-1"/>
    let mut tiers: HashMap<u32, Tier> = HashMap::new();
    let mut order: Vec<u32> = Vec::new();
    let mut scan = conf_xml.as_str();
    while let Some(pos) = scan.find("<trophy ") {
        scan = &scan[pos..];
        let Some(end) = scan.find('>') else { break };
        let tag = &scan[..=end];
        if let Some(id_str) = extract_attr(tag, "id")
            && let Ok(id) = id_str.parse::<u32>()
        {
            let tier = match extract_attr(tag, "ttype") {
                Some("P") => Tier::Platinum,
                Some("G") => Tier::Gold,
                Some("S") => Tier::Silver,
                _ => Tier::Bronze,
            };
            tiers.insert(id, tier);
            order.push(id);
        }
        scan = &scan[end + 1..];
    }

    // Parse names and details from TROP.SFM
    let mut meta: HashMap<u32, (String, String)> = HashMap::new();
    let mut tscan = text_xml.as_str();
    while let Some(pos) = tscan.find("<trophy ") {
        tscan = &tscan[pos..];
        let Some(close_pos) = tscan.find("</trophy>") else {
            break;
        };
        let block = &tscan[..close_pos];
        if let Some(id_str) = extract_attr(block, "id")
            && let Ok(id) = id_str.parse::<u32>()
        {
            let name = extract_tag_text(block, "name")
                .map(unescape_xml)
                .unwrap_or_else(|| format!("Trophy #{id}"));
            let detail = extract_tag_text(block, "detail")
                .map(unescape_xml)
                .unwrap_or_default();
            meta.insert(id, (name, detail));
        }
        tscan = &tscan[close_pos + 9..];
    }

    let mut out = Vec::with_capacity(order.len());
    for id in order {
        let (name, detail) = meta
            .remove(&id)
            .unwrap_or_else(|| (format!("Trophy #{id:03}"), String::new()));
        let tier = tiers.get(&id).copied().unwrap_or(Tier::Bronze);
        let icon_name = format!("TROP{id:03}.PNG");
        let icon = files.get(&icon_name).and_then(|bytes| {
            let img = cache.load(bytes.to_vec());
            img.wait().ok().map(|_| img)
        });
        out.push(Trophy {
            id,
            name,
            detail,
            tier,
            icon,
        });
    }

    Ok(out)
}
