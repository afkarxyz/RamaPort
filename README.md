# RamaPort

RamaPort is an unofficial native Windows x64 port of *Cars: Race-O-Rama* for PlayStation 3. It targets the US disc **BLUS30319** and renders with Direct3D 12.

## Play

Open `RamaPort.exe` from a packaged build and select your own decrypted disc ISO or extracted game folder. For a folder, select the disc root or its `PS3_GAME` directory. The launcher checks for `EBOOT.elf`, `CARS3.prx` and `CARS3.P3R` under `USRDIR`. First-time ISO setup also needs RPCS3 to prepare the executables. A packaged launcher looks for it under `tools/rpcs3/rpcs3.exe` beside `RamaPort.exe`.

## Source layout

| Path | Contents |
| --- | --- |
| `launcher/` | Rust launcher, UI and controller artwork, Windows resources, Cargo manifest and lockfile |
| `ramaport-recomp/` | Game-specific runtime entry point, camera and frame pacing changes, CMake project and Windows build script |
| `ps3recomp/` | Runtime SDK with RamaPort fixes, lifting tools, tests and documentation |
| `sdl3/` | SDL3 headers, Windows x64 controller DLL, version information and license |

Build the launcher from `launcher/ramaport/` with `cargo build --release --locked`. Run its tests from the same directory with `cargo test --locked`. The Rust version is pinned in `rust-toolchain.toml`.

The game runtime also needs PPU and SPU sources generated locally from your dump. Development builds use `out/` for local inputs and diagnostics and `dist/` for the assembled Windows package. [Game runtime build notes](ramaport-recomp/README.md)

## Credits and licenses

The launcher uses Rune and Astryx. Its manifest declares GPL-2.0-or-later. The modified ps3recomp runtime, its bundled ATRAC decoder, SDL3 and UI assets have their own notices. [Launcher manifest](launcher/ramaport/Cargo.toml) · [ps3recomp](ps3recomp/LICENSE) · [ATRAC decoder](ps3recomp/third_party/at3_standalone/COPYING.LGPLv2.1) · [SDL3](sdl3/LICENSE.txt) · [Controller artwork](launcher/assets/pads/LICENSE.txt)

*Cars: Race-O-Rama* and its characters belong to their respective owners.
