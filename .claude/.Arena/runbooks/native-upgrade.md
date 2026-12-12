# 原生版升級（已是原生版的電腦）

2026-12-12 從 2.0.2 升到 2.0.3 時照這個做，成功。

1. 版號：把 `native/Cargo.toml`、`native/Packager.toml`、`native/crates/{db,music,services,sync}/Cargo.toml` 裡的 `version = "舊版"` 改成新版，提交 `build(native): bump version to X`。
2. 建置（在 `native\`）：

```powershell
cargo build --release
Remove-Item env:NSISDIR -ErrorAction SilentlyContinue
cargo packager --release -c Packager.toml
```

3. 請使用者關閉 LizMeter（含系統匣）。確認 `Get-Process lizmeter` 沒有結果。
4. 備份（app 關閉後才做，資料庫才一致）。資料分在兩個地方：
   - 同步開啟時，`lizmeter.db` 在 `%APPDATA%\lizmeter`（私人資料夾）。
   - 附件與同步紀錄在資料資料夾：`%APPDATA%\lizmeter\data-location.json` 的 `dataDir`（這台是 `C:\Users\shotu\OneDrive\Apps`）底下的 `attachments` 與 `sync`。
   - `dataDir\LizMeter\lizmeter.db` 是 8 月的舊副本，不是使用中的資料庫。

```powershell
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$dst = "$env:USERPROFILE\lizmeter-backup-$stamp"
Copy-Item -Recurse "$env:APPDATA\lizmeter" $dst
$data = (Get-Content "$env:APPDATA\lizmeter\data-location.json" | ConvertFrom-Json).dataDir
foreach ($d in 'attachments','sync') { if (Test-Path "$data\$d") { Copy-Item -Recurse "$data\$d" "$dst\dataDir-$d" } }
```

5. 靜默安裝：`Start-Process native\target\packager\lizmeter_X_x64-setup.exe -ArgumentList '/S' -Wait -PassThru`，結束代碼要是 `0`。
6. 確認：
   - 登錄檔 `HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*` 中 LizMeter 的 `DisplayVersion` 是新版。
   - `Get-FileHash "$env:LOCALAPPDATA\LizMeter\lizmeter.exe"` 與 `native\target\release\lizmeter.exe` 相同。
