"""Build the Windows player ZIP from release binaries and a clean RPCS3 archive."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
RPCS3_COMMIT = "4421bdee3e4584e51d389183eb236b8090a1bcdf"
RPCS3_SHA256 = "cb4f32917320d86c6778a15c8b64a26e9d7d35421f1e23448fbd1ece74535014"


def package(args):
    if hashlib.sha256(args.rpcs3.read_bytes()).hexdigest() != RPCS3_SHA256:
        raise ValueError("Expected the official RPCS3 0.0.43-20673 Windows x64 archive")
    if hashlib.sha256(args.pkglens.read_bytes()).hexdigest() != "a8b73b79a84b11dd4ce30235deb7f9ad975b8ad9e37f74c71dd606d49699a0c9":
        raise ValueError("Expected the official PkgLens 1.1.0 Windows x64 archive")
    out = args.output.resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        app = Path(tmp) / "RamaPort"
        runtime = app / "RamaPort.Runtime"
        rpc = runtime / "tools/rpcs3"
        licenses = runtime / "licenses"
        rpc.mkdir(parents=True)
        licenses.mkdir()
        shutil.copyfile(ROOT / "launcher/ramaport/target/release/ramaport.exe", app / "RamaPort.exe")
        shutil.copy2(ROOT / "ramaport-recomp/build/RamaPortGame.exe", runtime)
        shutil.copy2(ROOT / "sdl3/lib/x64/SDL3.dll", runtime)
        shutil.copy2(args.clang64 / "bin/libc++.dll", runtime)
        shutil.copy2(ROOT / "docs/QUICKSTART.md", app)
        template = ROOT / "dist/RamaPort/RamaPort.Runtime/saves/builtin_100"
        save = runtime / "saves/builtin_100"
        (save / "BLUS30319-0").mkdir(parents=True)
        shutil.copy2(template / "NPWR00798.json", save)
        for name in ("0_DATA.DAT", "0_HEADER.DAT", "PARAM.SFO", "PARAM.PFD", "ICON0.PNG"):
            shutil.copy2(template / "BLUS30319-0" / name, save / "BLUS30319-0")

        # Use upstream files, never a used emulator profile. Omit the sample programs.
        subprocess.run(["7z", "x", str(args.rpcs3.resolve()), f"-o{rpc}", "-x!test", "-y"],
                       check=True, stdout=subprocess.DEVNULL)
        portable = runtime / "tools/pkglens"
        portable.mkdir()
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
            "RPCS3-GPL-2.0.txt": f"https://raw.githubusercontent.com/RPCS3/rpcs3/{RPCS3_COMMIT}/LICENSE",
            "LGPL-3.0.txt": "https://raw.githubusercontent.com/qt/qtbase/v6.12.1/LICENSES/LGPL-3.0-only.txt",
            "GPL-3.0.txt": "https://raw.githubusercontent.com/qt/qtbase/v6.12.1/LICENSES/GPL-3.0-only.txt",
            "DejaVu.txt": "https://raw.githubusercontent.com/dejavu-fonts/dejavu-fonts/version_2_37/LICENSE",
        }.items():
            with urllib.request.urlopen(url, timeout=30) as response:
                (licenses / name).write_bytes(response.read())
        (licenses / "SOURCES.txt").write_text(
            f"RPCS3 0.0.43-20673\nhttps://github.com/RPCS3/rpcs3/tree/{RPCS3_COMMIT}\n"
            f"https://github.com/RPCS3/rpcs3-binaries-win/releases/tag/build-{RPCS3_COMMIT}\n"
            "Qt and FFmpeg DLLs are supplied by that RPCS3 build.\n"
            "https://www.qt.io/licensing/\nhttps://ffmpeg.org/legal.html\n"
            "PkgLens CLI 1.1.0: https://github.com/primetime43/PkgLens/tree/v1.1.0\n"
            "RamaPort: https://github.com/afkarxyz/RamaPort\n", encoding="utf-8")

        archive_path = Path(tmp) / out.name
        with zipfile.ZipFile(archive_path, "w", zipfile.ZIP_DEFLATED, compresslevel=7) as archive:
            for path in sorted(app.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(app.parent))
        with zipfile.ZipFile(archive_path) as archive:
            bad = archive.testzip()
            if bad:
                raise ValueError(f"ZIP verification failed for {bad}")
        archive_path.replace(out)
    print(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rpcs3", type=Path, default=ROOT / "out/tools/rpcs3/rpcs3.7z")
    parser.add_argument("--clang64", type=Path, default=Path("C:/msys64/clang64"))
    parser.add_argument("--pkglens", type=Path, default=ROOT / "out/tools/pkglens/PkgLens-1.1.0-win-x64.zip")
    parser.add_argument("--output", type=Path, default=ROOT / "dist/RamaPort-Windows-x64.zip")
    package(parser.parse_args())
