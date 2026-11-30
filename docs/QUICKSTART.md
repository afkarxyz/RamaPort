# RamaPort Player Guide

## First launch with the portable ZIP

1. Extract the **entire ZIP** into a folder you can write to. Open `RamaPort.exe`. The portable package includes `RamaPort.Runtime\tools\rpcs3\rpcs3.exe` and `RamaPort.Runtime\tools\pkglens\PkgLens-CLI.exe`.
2. Select your own *Cars: Race-O-Rama* disc dump. The portable launcher supports the US disc (`BLUS30319`) and the European disc (`BLES00620`). Select a **decrypted disc ISO**, or choose the **extracted disc folder** containing `PS3_GAME`. You can also choose `PS3_GAME` itself.
3. Click **Play**. The launcher prepares `EBOOT.elf` and `CARS3.prx` automatically, using the bundled RPCS3 or its standalone fallback. For an extracted dump, leave the original `EBOOT.BIN`, `CARS3.SPRX`, and `CARS3.P3R` in `PS3_GAME\USRDIR`. The launcher can also use executables you already decrypted in that folder.

A decrypted disc ISO can still contain encrypted game executables. On the first launch, RamaPort caches those two executables under `%LOCALAPPDATA%\RamaPort\iso_cache\<disc ID>\`. Later launches reuse them. Keep the ISO or extracted folder available for the rest of the game data.

To change resolution or frame rate, open **Settings → Display & Graphics**, choose a preset or adjust the settings, then click **Save Settings**.

## Using the older 27 MB ZIP (USA only)

On a fresh PC, this package needs one extra step before it can play a USA ISO. It contains the launcher and game runtime but omits the decryption tools. A PC that has already played the game may have both executables cached, which is why the same ZIP can work immediately there.

The simplest option is to use the portable ZIP described above. To keep using the older package, follow the row that matches your source.

| Your game source | What to do before clicking Play |
| --- | --- |
| **USA ISO** | Extract the full RPCS3 Windows archive into `tools\rpcs3\` beside `RamaPort.exe`, so the executable is at `tools\rpcs3\rpcs3.exe`. Select your decrypted USA ISO and click **Play**. If you already decrypted your own USA executables, you can instead put **both** `EBOOT.elf` and `CARS3.prx` in `%LOCALAPPDATA%\RamaPort\iso_cache\BLUS30319\`. |
| **Extracted USA folder** | Use RPCS3’s **Decrypt PS3 Binaries** command on `EBOOT.BIN` and `CARS3.SPRX` from your dump. Keep the resulting `EBOOT.elf` and `CARS3.prx` alongside `CARS3.P3R` in `PS3_GAME\USRDIR`, then select the disc folder in RamaPort. |
| **European ISO or folder** | Use the portable launcher, which recognizes `BLES00620` and uses its own European cache. |

If the older launcher reports `rpcs3.exe not found`, check the executable path in the **USA ISO** row. You can paste the cache path directly into the Windows File Explorer address bar. [Official RPCS3 download](https://rpcs3.net/download)
