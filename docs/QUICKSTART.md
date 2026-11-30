# RamaPort Player Guide

1. On a Windows x64 PC with Direct3D 12 support, extract the full RamaPort package and open `RamaPort.exe`.
2. Select your decrypted disc ISO, extracted disc root, or its `PS3_GAME` folder. RamaPort recognizes the US (`BLUS30319`) and European (`BLES00620`) editions. Keep the original `EBOOT.BIN`, `CARS3.SPRX`, and `CARS3.P3R` together in the extracted folder’s `USRDIR`.
3. Click **Play**. On first launch, RamaPort uses the bundled RPCS3 to decrypt the game executables into a separate cache for each region. If RPCS3’s system libraries are unavailable, the launcher uses the bundled standalone PkgLens CLI. Later launches reuse the cached files. Folders with prepared `EBOOT.elf` and `CARS3.prx` can be played directly.
4. To change resolution or frame rate, open **Settings → Display & Graphics**, choose a preset or adjust the settings, then click **Save Settings**.
