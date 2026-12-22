"""Build the Windows player ZIP from release binaries.

PkgLens prepares the game executables. RPCS3 did too until v1.0.13, and made every
update twice the size for a step that runs once (#8); the launcher still uses a copy
left in RamaPort.Runtime/tools/rpcs3 by an older version.
"""
import argparse
import ctypes
import hashlib
from pathlib import Path
import re
import shutil
import struct
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def source_version():
    manifest = (ROOT / "launcher/ramaport/Cargo.toml").read_text(encoding="utf-8")
    return re.search(r'^version = "([^"]+)"', manifest, re.M).group(1)


def exe_version(path):
    """FileVersion embedded in a Windows executable, or "" when it has none."""
    api = ctypes.WinDLL("version")
    size = api.GetFileVersionInfoSizeW(str(path), None)
    data = ctypes.create_string_buffer(size)
    if not size or not api.GetFileVersionInfoW(str(path), 0, size, data):
        return ""
    value, length = ctypes.c_void_p(), ctypes.c_uint()
    if not api.VerQueryValueW(data, "\\", ctypes.byref(value), ctypes.byref(length)):
        return ""
    high, low = struct.unpack_from("<II", ctypes.string_at(value, length.value), 8)
    return f"{high >> 16}.{high & 0xFFFF}.{low >> 16}"


def package(args):
    if hashlib.sha256(args.pkglens.read_bytes()).hexdigest() != "a8b73b79a84b11dd4ce30235deb7f9ad975b8ad9e37f74c71dd606d49699a0c9":
        raise ValueError("Expected the official PkgLens 1.1.0 Windows x64 archive")
    launcher = ROOT / "launcher/ramaport/target/release/ramaport.exe"
    if exe_version(launcher) != source_version():
        raise ValueError(f"ramaport.exe is v{exe_version(launcher) or '?'}, the source is v{source_version()}: rebuild it")
    # One folder per version: the asset name is fixed, so an older ZIP must never sit in its place.
    out = (args.output or ROOT / f"dist/v{source_version()}/RamaPort-Windows-x64.zip").resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        app = Path(tmp) / "RamaPort"
        runtime = app / "RamaPort.Runtime"
        licenses = runtime / "licenses"
        licenses.mkdir(parents=True)
        shutil.copyfile(launcher, app / "RamaPort.exe")
        shutil.copy2(ROOT / "ramaport-recomp/build/RamaPortGame.exe", runtime)
        shutil.copy2(ROOT / "sdl3/lib/x64/SDL3.dll", runtime)
        shutil.copy2(args.clang64 / "bin/libc++.dll", runtime)
        shutil.copy2(ROOT / "docs/QUICKSTART.md", app)
        shutil.copy2(ROOT / "recomplauncher.json", app)
        template = ROOT / "dist/RamaPort/RamaPort.Runtime/saves/builtin_100"
        save = runtime / "saves/builtin_100"
        (save / "BLUS30319-0").mkdir(parents=True)
        shutil.copy2(template / "NPWR00798.json", save)
        for name in ("0_DATA.DAT", "0_HEADER.DAT", "PARAM.SFO", "PARAM.PFD", "ICON0.PNG"):
            shutil.copy2(template / "BLUS30319-0" / name, save / "BLUS30319-0")

        # Compiled shaders, so a first race does not stutter. Never ship gamedata: extracting
        # the ZIP over an older folder would replace the player's own save.
        shaders = sorted((ROOT / "dist/RamaPort/RamaPort.Runtime/shadercache").glob("*.cso"))
        if not shaders:
            raise ValueError("dist/RamaPort/RamaPort.Runtime/shadercache has no compiled shaders")
        (runtime / "shadercache").mkdir()
        for shader in shaders:
            shutil.copy2(shader, runtime / "shadercache")

        portable = runtime / "tools/pkglens"
        portable.mkdir(parents=True)
        with zipfile.ZipFile(args.pkglens) as helper:
            (portable / "PkgLens-CLI.exe").write_bytes(helper.read("PkgLens-CLI-1.1.0.exe"))
            (licenses / "PkgLens.txt").write_bytes(helper.read("LICENSE"))
            (licenses / "BouncyCastle.md").write_bytes(helper.read("licenses/BouncyCastle-LICENSE.md"))

        notices = {
            "ps3recomp.txt": ROOT / "ps3recomp/LICENSE",
            "ATRAC.txt": ROOT / "ps3recomp/third_party/at3_standalone/COPYING.LGPLv2.1",
            "SDL3.txt": ROOT / "sdl3/LICENSE.txt",
            "libc++.txt": args.clang64 / "share/licenses/libc++/LICENSE",
            "Astryx.txt": ROOT / "launcher/src/bin/ramaport/astryx/assets/astryx.LICENSE",
            "Figtree.txt": ROOT / "launcher/src/bin/ramaport/astryx/assets/figtree.OFL",
            "Lucide.txt": ROOT / "launcher/assets/lucide/LICENSE",
            "Controller-art.txt": ROOT / "launcher/assets/pads/LICENSE.txt",
        }
        for font in (ROOT / "launcher/src/bin/ramaport/astryx/assets/themes/fonts").glob("*/OFL.txt"):
            notices[f"{font.parent.name}-OFL.txt"] = font
        for name, source in notices.items():
            shutil.copy2(source, licenses / name)
        for name, url in {
            "DejaVu.txt": "https://raw.githubusercontent.com/dejavu-fonts/dejavu-fonts/version_2_37/LICENSE",
        }.items():
            with urllib.request.urlopen(url, timeout=30) as response:
                (licenses / name).write_bytes(response.read())
        (licenses / "SOURCES.txt").write_text(
            "PkgLens CLI 1.1.0: https://github.com/primetime43/PkgLens/tree/v1.1.0\n"
            "RamaPort: https://github.com/afkarxyz/RamaPort\n", encoding="utf-8")

        archive_path = Path(tmp) / out.name
        with zipfile.ZipFile(archive_path, "w", zipfile.ZIP_DEFLATED, compresslevel=7) as archive:
            for path in sorted(app.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(app))
        with zipfile.ZipFile(archive_path) as archive:
            bad = archive.testzip()
            if bad:
                raise ValueError(f"ZIP verification failed for {bad}")
        archive_path.replace(out)
    print(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clang64", type=Path, default=Path("C:/msys64/clang64"))
    parser.add_argument("--pkglens", type=Path, default=ROOT / "out/tools/pkglens/PkgLens-1.1.0-win-x64.zip")
    parser.add_argument("--output", type=Path)
    package(parser.parse_args())
