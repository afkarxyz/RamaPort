# RamaPort game runtime

The Windows x64 target is `RamaPortGame.exe`. The tracked C++ and C sources implement the title-specific boot sequence, runtime bridges, geometry dispatch, camera and display handling. CMake links these with the sibling `ps3recomp/` runtime and enables SDL3 controller support using the sibling `sdl3/` directory.

## Local build inputs

| Path relative to this directory | Expected contents |
| --- | --- |
| `../out/game/PS3_GAME/USRDIR/` | Your extracted BLUS30319 files, including the decrypted `EBOOT.elf` and `CARS3.prx` |
| `recompiled/` | BLUS30319 PPU output including `ppu_recomp.h`, the function table and the split `ppu_recomp_*.cpp` units |
| `spu/` | Lifted title workloads including `cars3_job0_edgegeom/`, the other geometry/fragment jobs and `spu_workloads.c` |

Supply the title-specific lifts from your local porting workspace. The build applies the camera and flip patches to PPU units 001 and 002 in the build directory. The exact function discovery and unit split matter for these patches. The toolkit describes the underlying generation steps in its [PPU guide](../ps3recomp/docs/PPU_RECOMP.md) and [SPU guide](../ps3recomp/docs/SPU_LIFTER.md).

## Build and run

Install MSYS2 CLANG64 with Clang, CMake and Ninja, plus Python on PATH. The build script recreates its local `build/` directory. Run it from the repository root in PowerShell.

```powershell
.\ramaport-recomp\build.cmd
```

The script uses the toolchain in `C:\msys64\clang64\bin`. To use lifts stored elsewhere, configure CMake with `-DRECOMP_DIR=<ppu-directory>` and `-DSPU_DIR=<spu-directory>`.

For the packaged layout, put the launcher at `dist/RamaPort/RamaPort.exe`. Place the game executable, the matching CLANG64 `libc++.dll` and `sdl3/lib/x64/SDL3.dll` under `dist/RamaPort/RamaPort.Runtime/`. Select your game source in the launcher. Local saves, RPCS3, shader caches and crash logs stay outside the source tree published to GitHub.
