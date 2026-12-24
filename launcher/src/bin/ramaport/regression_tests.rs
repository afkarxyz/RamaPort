use super::*;
use tempfile::tempdir;

fn write_save(dir: &Path, data: &[u8]) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("0_DATA.DAT"), data).unwrap();
    fs::write(dir.join("0_HEADER.DAT"), b"header").unwrap();
}

fn disc_metadata(title: &[u8; 9]) -> Vec<u8> {
    let mut sfo = vec![0; 36];
    sfo[..4].copy_from_slice(b"\0PSF");
    sfo[8..12].copy_from_slice(&36u32.to_le_bytes());
    sfo[12..16].copy_from_slice(&48u32.to_le_bytes());
    sfo[16..20].copy_from_slice(&1u32.to_le_bytes());
    sfo[24..28].copy_from_slice(&10u32.to_le_bytes());
    sfo.extend_from_slice(b"TITLE_ID\0\0\0\0");
    sfo.extend_from_slice(title);
    sfo.push(0);
    sfo
}

#[test]
fn repeat_import_keeps_both_slots_and_reserves_builtin_names() {
    let tmp = tempdir().unwrap();
    let slots = tmp.path().join("slots");
    let src = tmp.path().join("source");
    write_save(&src, b"first");
    let first = import_save(&src, &slots, "BLUS30319-0", Region::Usa).unwrap();
    write_save(&src, b"second");
    let second = import_save(&src, &slots, "BLUS30319-0", Region::Usa).unwrap();
    assert_ne!(first, second);
    for (id, data) in [(first, b"first".as_slice()), (second, b"second".as_slice())] {
        assert_eq!(fs::read(slots.join(id).join("BLUS30319-0/0_DATA.DAT")).unwrap(), data);
    }
    for reserved in ["DEFAULT", "builtin_100"] {
        let id = import_save(&src, &slots, reserved, Region::Usa).unwrap();
        assert!(!id.eq_ignore_ascii_case(reserved));
    }
}

#[test]
fn export_round_trip_preserves_files_and_existing_backup() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("source");
    let target = tmp.path().join("BLUS30319-0");
    write_save(&src, b"original");
    fs::write(src.join("ICON0.PNG"), b"icon").unwrap();
    export_save(&src, &target).unwrap();
    fs::write(src.join("0_DATA.DAT"), b"new").unwrap();
    assert_eq!(export_save(&src, &target).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    let slots = tmp.path().join("slots");
    let id = import_save(&target, &slots, "restored", Region::Usa).unwrap();
    let restored = slots.join(id).join("BLUS30319-0");
    assert_eq!(fs::read(restored.join("0_DATA.DAT")).unwrap(), b"original");
    assert_eq!(fs::read(restored.join("ICON0.PNG")).unwrap(), b"icon");
    assert!(restored.join("PARAM.SFO").is_file());
}

#[test]
fn incomplete_save_leaves_no_slot_or_export() {
    let tmp = tempdir().unwrap();
    let slots = tmp.path().join("slots");
    let src = tmp.path().join("source");
    write_save(&src, b"part");
    fs::remove_file(src.join("0_HEADER.DAT")).unwrap();
    assert!(import_save(&src, &slots, "partial", Region::Usa).is_err());
    assert_eq!(fs::read_dir(slots).unwrap().count(), 0);
    let target = tmp.path().join("BLUS30319-0");
    assert!(export_save(&src, &target).is_err());
    assert!(!target.exists());
}

#[test]
fn source_checks_title_and_required_files_from_both_folder_layouts() {
    let tmp = tempdir().unwrap();
    let game = tmp.path().join("PS3_GAME");
    let usr = game.join("USRDIR");
    fs::create_dir_all(&usr).unwrap();
    let mut elf = [0; 64];
    elf[..4].copy_from_slice(b"\x7fELF");
    fs::write(usr.join("EBOOT.elf"), elf).unwrap();
    assert!(!is_valid_source(tmp.path()));
    for name in ["CARS3.prx", "CARS3.P3R"] {
        fs::write(usr.join(name), elf).unwrap();
    }
    let sfo = game.join("PARAM.SFO");
    fs::write(&sfo, disc_metadata(b"BLUS30319")).unwrap();
    assert_eq!(Disc::open(&game), Disc::open(tmp.path()));
    assert!(is_valid_source(&game));
    let mut other = disc_metadata(b"BLUS00000");
    other.extend_from_slice(b"BLUS30319");
    fs::write(&sfo, other).unwrap();
    assert!(!is_valid_source(&game));
    fs::remove_file(sfo).unwrap();
    assert!(is_valid_source(&game));
}

#[test]
fn settings_round_trip_and_invalid_control_maps_restore_default_bindings() {
    let tmp = tempdir().unwrap();
    let ini = tmp.path().join("profile/settings.ini");
    let mut s = Settings::default();
    assert!(s.skip_intro);
    s.save(&ini).unwrap();
    s.pad_map.swap(0, 3);
    s.skip_intro = false;
    assert!(s.anti_aliasing && s.sharpening);
    s.sharpening = false;
    assert_eq!(s.glyph_style, "auto");
    s.glyph_style = "xbox".into();
    s.size = "3440x1440".into();
    s.rate = "Unlimited".into();
    s.save(&ini).unwrap();
    let restored = Settings::load(&ini);
    assert_eq!(restored.pad_map, s.pad_map);
    assert!(!restored.skip_intro);
    assert!(restored.anti_aliasing);
    assert!(!restored.sharpening);
    assert_eq!(restored.glyph_style, "xbox");
    fs::write(&ini, "glyph_style=sega\n").unwrap();
    assert_eq!(Settings::load(&ini).glyph_style, "auto");
    assert_eq!(restored.size, s.size);
    assert_eq!(restored.rate, s.rate);
    for invalid in ["0,0,2,3,4,5,6,7,8,9,10,11,12,13,14", "1,X,0,2,3,4,5,6,7,8,9,10,11,12,13,14"] {
        fs::write(&ini, format!("pad_map={invalid}\n")).unwrap();
        assert_eq!(Settings::load(&ini).pad_map, DEFAULT_PAD_MAP);
    }
}

#[test]
fn european_raw_folder_uses_its_own_cache_and_original_disc_root() {
    let tmp = tempdir().unwrap();
    let game = tmp.path().join("PS3_GAME");
    let usr = game.join("USRDIR");
    fs::create_dir_all(&usr).unwrap();
    for name in ["EBOOT.BIN", "CARS3.SPRX", "CARS3.P3R"] {
        fs::write(usr.join(name), b"disc input").unwrap();
    }
    fs::write(game.join("PARAM.SFO"), disc_metadata(b"BLES00620")).unwrap();
    let disc = Disc::open(&game).unwrap();
    assert_eq!(disc.region, Region::Europe);
    assert_eq!(Disc::open(tmp.path()).unwrap(), disc);
    let cache = tmp.path().join("cache");
    let mut elf = [0; 64];
    elf[..4].copy_from_slice(b"\x7fELF");
    for region in [Region::Usa, Region::Europe] {
        let dir = cache.join(region.id());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("EBOOT.elf"), elf).unwrap();
        fs::write(dir.join("CARS3.prx"), elf).unwrap();
        if region == Region::Usa {
            assert!(disc.prepare(&cache, &[]).is_err());
        }
    }
    let files = disc.prepare(&cache, &[]).unwrap();
    assert_eq!(files.root, tmp.path());
    assert!(files.iso.is_none());
    assert_eq!(files.eboot, cache.join("BLES00620/EBOOT.elf"));
    assert_eq!(files.prx, cache.join("BLES00620/CARS3.prx"));
    assert!(!usr.join("EBOOT.elf").exists());
    fs::write(usr.join("CARS3.prx"), elf).unwrap();
    assert_eq!(disc.prepare(&cache, &[]).unwrap().prx, usr.join("CARS3.prx"));
    fs::write(cache.join("BLES00620/EBOOT.elf"), []).unwrap();
    assert!(disc.prepare(&cache, &[]).is_err());
}

#[test]
fn european_save_round_trips_with_the_european_directory_name() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("BLES00620-0");
    let slots = tmp.path().join("slots");
    write_save(&src, b"Europe");
    let id = import_save(&src, &slots, "My save", Region::Europe).unwrap();
    let target = tmp.path().join("backup/BLES00620-0");
    fs::create_dir(target.parent().unwrap()).unwrap();
    export_save(&slots.join(id).join(Region::Europe.save_name()), &target).unwrap();
    assert_eq!(fs::read(target.join("0_DATA.DAT")).unwrap(), b"Europe");
}

#[test]
fn old_logs_are_kept_for_three_sessions() {
    let tmp = tempdir().unwrap();
    for session in 1..=5 {
        keep_old_logs(tmp.path());
        fs::write(tmp.path().join("game.log"), session.to_string()).unwrap();
    }
    let read = |name: &str| fs::read_to_string(tmp.path().join(name)).unwrap();
    assert_eq!(
        [read("game.log"), read("game.1.log"), read("game.2.log"), read("game.3.log")],
        ["5", "4", "3", "2"]
    );
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 4);

    assert!(!lost_gpu_recently(tmp.path()));
    fs::write(tmp.path().join("game.log"), "ok\n[D3D12] PRESENT FAILED #1 hr=0x887A0005").unwrap();
    for _ in 0..3 {
        keep_old_logs(tmp.path());
        assert!(lost_gpu_recently(tmp.path()));
        fs::write(tmp.path().join("game.log"), "ok").unwrap();
    }
    keep_old_logs(tmp.path());
    assert!(!lost_gpu_recently(tmp.path()));
}
