# RamaPort

![Windows x64](https://img.shields.io/badge/Windows-x64-0078d4?labelColor=black)
![Renderer: Direct3D 12](https://img.shields.io/badge/Renderer-Direct3D%2012-22c55e?labelColor=black)
![PS3 disc: BLUS30319](https://img.shields.io/badge/PS3-BLUS30319-ffcb47?labelColor=black)

An unofficial native Windows x64 port of *Cars: Race-O-Rama* for PlayStation 3.

> Bring your own copy of the US PS3 disc (**BLUS30319**). RamaPort reads a decrypted ISO or an extracted game folder.

![RamaPort Garage showing Lightning McQueen and the Play button](docs/images/ramaport/RamaPort-Launcher.png)

## Getting Started

1. On a Windows x64 PC with Direct3D 12 support, extract the full RamaPort package and open `RamaPort.exe`.
2. Choose your game source. For a **decrypted ISO**, first-time setup uses RPCS3 to prepare the game executables. Place RPCS3 at `tools/rpcs3/rpcs3.exe` beside the launcher. For an **extracted folder**, select the disc root or `PS3_GAME`. Its `USRDIR` folder must contain `EBOOT.elf`, `CARS3.prx`, and `CARS3.P3R`.
3. Click **Play** in the Garage. To change the resolution or frame rate, open **Settings → Display & Graphics**, choose a preset or adjust the settings, then click **Save Settings**.

<details>
<summary>View display and graphics settings</summary>

![RamaPort Settings showing resolution, frame rate, VSync, and rendering quality](docs/images/ramaport/RamaPort-Settings.png)

</details>

## Building from Source

From `launcher/ramaport/`, run `cargo build --release --locked` to build the launcher or `cargo test --locked` to run its tests. The game runtime also requires PPU and SPU sources generated locally from your disc. [Runtime build instructions](ramaport-recomp/README.md)

## Credits

RamaPort uses ps3recomp for the game runtime, SDL3 for controller support, and Rune and Astryx for the launcher. The launcher is licensed under GPL-2.0-or-later. *Cars: Race-O-Rama* and its characters belong to their respective owners.

[Launcher manifest](launcher/ramaport/Cargo.toml) · [ps3recomp license](ps3recomp/LICENSE) · [SDL3 license](sdl3/LICENSE.txt) · [ATRAC decoder license](ps3recomp/third_party/at3_standalone/COPYING.LGPLv2.1) · [Controller artwork](launcher/assets/pads/LICENSE.txt)
