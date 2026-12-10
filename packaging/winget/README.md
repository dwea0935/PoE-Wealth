# WinGet Packaging (`Dwea.PoEWealth`)

This folder holds ready-to-submit [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) manifests for installing and upgrading **PoE Wealth** cleanly on Windows via `winget`:

```powershell
winget install Dwea.PoEWealth
winget upgrade Dwea.PoEWealth
```

## Generating Manifests for a New Release

After a tagged GitHub Release finishes publishing `poe-wealth-windows-x86_64.zip` and `release-manifest.json`, run:

```bash
python3 scripts/generate_winget_manifests.py \
  --version 1.3.0 \
  --sha256 <WINDOWS_ZIP_SHA256> \
  --release-date YYYY-MM-DD
```

(Or pass `--manifest release-manifest.json` directly.)

## Submitting to `microsoft/winget-pkgs`

1. Fork `https://github.com/microsoft/winget-pkgs` and copy `packaging/winget/manifests/d/Dwea/PoEWealth/<version>/` into your fork's `manifests/d/Dwea/PoEWealth/<version>/`.
2. On Windows, optionally validate locally with:
   ```powershell
   winget validate --manifest manifests\d\Dwea\PoEWealth\<version>
   ```
3. Open a pull request against `microsoft/winget-pkgs` (or automate future releases with `vedantmgoyal9/winget-releaser` once the initial package PR is merged).
