# RamaPort game runtime

The Windows x64 target is `RamaPortGame.exe`. The tracked C++ and C sources implement the title-specific boot sequence, runtime bridges, geometry dispatch, camera and display handling. CMake links these with the sibling `ps3recomp/` runtime and enables SDL3 controller support using the sibling `sdl3/` directory.

## Local build inputs

| Path relative to this directory | Expected contents |
| --- | --- |
| `../out/game/PS3_GAME/USRDIR/` | Your extracted BLUS30319 files, including the decrypted `EBOOT.elf` and `CARS3.prx` |
| `recompiled/` | BLUS30319 PPU output including `ppu_recomp.h`, the function table and the split `ppu_recomp_*.cpp` units |
| `spu/` | Lifted title workloads including `cars3_job0_edgegeom/`, the other geometry/fragment jobs and `spu_workloads.c` |

Supply the title-specific lifts from your local porting workspace. The build applies the camera and flip patches to PPU units 001 and 002 in the build directory. The exact function discovery and unit split matter for these patches. For `cars3_job0_edgegeom`, also give the lifter these entry points, each ending where the function around it ends: `0x1DF4`, `0x1E1C`, `0x1E44`, `0x1E64`, `0x44B8`, `0x4554`, `0x4F30`, `0x4F48` and `0x4F78`. Discovery misses them because only computed branches reach them, and the crowd geometry is much slower without them. The toolkit describes the underlying generation steps in its [PPU guide](../ps3recomp/docs/PPU_RECOMP.md) and [SPU guide](../ps3recomp/docs/SPU_LIFTER.md).

## Build and run

Install MSYS2 CLANG64 with Clang, CMake and Ninja, plus Python on PATH. The build script recreates its local `build/` directory. Run it from the repository root in PowerShell.

```powershell
.\ramaport-recomp\build.cmd
```

The script uses the toolchain in `C:\msys64\clang64\bin`. To use lifts stored elsewhere, configure CMake with `-DRECOMP_DIR=<ppu-directory>` and `-DSPU_DIR=<spu-directory>`.

## Package the Windows release

After building the launcher and game in Release mode, run the packaging script from the repository root. It reads the built-in save template from `dist/RamaPort/RamaPort.Runtime/saves/builtin_100/`. Supply the official RPCS3 0.0.43-20673 Windows x64 archive at `out/tools/rpcs3/rpcs3.7z` (or pass `--rpcs3`) and the official PkgLens 1.1.0 Windows x64 ZIP at `out/tools/pkglens/PkgLens-1.1.0-win-x64.zip` (or pass `--pkglens`). The script uses 7-Zip and retrieves third-party notices during packaging.

```powershell
python tools/package_windows.py
```

The output is `dist/RamaPort-Windows-x64.zip`. Users extract it and run `RamaPort.exe`. The launcher finds RPCS3 under `RamaPort.Runtime/tools/rpcs3/`.
