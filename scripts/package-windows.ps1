Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Resolve-Path (Join-Path $ScriptDir '..')
Set-Location $RepoRoot

$CargoToml = Get-Content (Join-Path $RepoRoot 'Cargo.toml') -Raw
$VersionMatch = [regex]::Match($CargoToml, '(?m)^version\s*=\s*"([^"]+)"')
$Version = if ($VersionMatch.Success) { $VersionMatch.Groups[1].Value } else { '0.1.0' }

$OutRoot = Join-Path $RepoRoot 'dist\windows'
$PackageName = "petxcursor-$Version-windows-x64"
$StageDir = Join-Path $OutRoot $PackageName
$ZipPath = Join-Path $OutRoot "$PackageName.zip"
$ShaPath = "$ZipPath.sha256"

Write-Host "==> Building release binary (petxcursor v$Version, Windows x64)..."
cargo build --release -p petxcursor-app

$BinSrc = Join-Path $RepoRoot 'target\release\petxcursor.exe'
if (-not (Test-Path $BinSrc)) {
    throw "Release binary not found at $BinSrc"
}

Write-Host "==> Assembling portable directory $StageDir..."
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
if (Test-Path $ShaPath) { Remove-Item -Force $ShaPath }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

$ExeDst = Join-Path $StageDir 'petxcursor.exe'
Copy-Item $BinSrc $ExeDst -Force

$IcoDst = Join-Path $StageDir 'petxcursor.ico'
Write-Host "==> Rendering multi-resolution petxcursor.ico from built-in cat art..."
& $ExeDst --export-icon $IcoDst --pack builtin-black-cat

$ManifestPath = Join-Path $StageDir 'petxcursor.exe.manifest'
$ManifestXml = @'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity
    version="1.0.0.0"
    processorArchitecture="amd64"
    name="petxcursor"
    type="win32"
  />
  <description>petxcursor Desktop Pet Cursor</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 and Windows 11 -->
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
'@
Set-Content -Path $ManifestPath -Value $ManifestXml -Encoding UTF8

$ReadmePath = Join-Path $StageDir 'README.txt'
$ReadmeText = @"
petxcursor v$Version (Windows x64 Portable)
==========================================

Quick Start / 快速开始
----------------------
1. Double-click petxcursor.exe to start the low-memory desktop pet overlay in the system tray.
   双击 petxcursor.exe 启动常驻低内存桌面宠物（运行于系统托盘，默认伴随模式）。
2. Right-click or double-click the cat tray icon to open Settings & Live Preview (--settings).
   右键或双击系统托盘小猫图标打开“设置与实时预览”窗口（关闭即退出子进程并 100% 释放 UI 内存）。
3. Press Ctrl+Alt+Shift+P at any time to pause/show the pet and immediately restore the native Windows cursor.
   任何时候按 Ctrl+Alt+Shift+P 均可一键暂停/显示宠物并立即恢复原生系统光标。

Cursor Modes & Watchdog / 伴随与替换双模式
------------------------------------------
- Companion Mode (default): Keeps your native Windows cursor untouched while the cat follows alongside.
- Replace Mode (opt-in): Hides standard cursors with smooth hotspot morphing and spawns a tiny
  `petxcursor.exe --watchdog <pid>` recovery helper that restores all system cursors within 3 seconds
  if the main process ever exits unexpectedly.

Audio, Blacklist & Fullscreen Pause / 音效与防打扰
--------------------------------------------------
- Interaction sounds use pack audio when present or built-in soft synthesized cues, automatically
  releasing the OS audio output stream after 5 seconds of idle time.
- Configure app blacklists (e.g., blender.exe, VALORANT) and automatic fullscreen pause in Settings -> Audio & Focus.

Custom PetPacks / 自定义宠物包
------------------------------
- Import folders or .petpack/.zip archives via drag-and-drop in Settings -> Pet Library,
  or export a starter template via: petxcursor.exe --export-template .\my-cat-pack
"@
Set-Content -Path $ReadmePath -Value $ReadmeText -Encoding UTF8

Write-Host "==> Creating portable archive $ZipPath..."
Compress-Archive -Path $StageDir -DestinationPath $ZipPath -Force

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
[System.IO.File]::WriteAllText($ShaPath, "$Hash  $PackageName.zip`n", [System.Text.Encoding]::ASCII)

Write-Host "==> Windows packaging complete:"
Write-Host "    Folder:   $StageDir"
Write-Host "    Archive:  $ZipPath"
Write-Host "    SHA-256:  $Hash"
