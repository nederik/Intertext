# Packs the release downloads into ./release from the built apps. Runs on Windows and Linux (PowerShell 7 or
# Windows PowerShell). Defaults find a local Windows build (npm run app:release); the release workflow passes the
# Windows and Linux builds explicitly.
#
#   Intertext-<v>-windows-setup.exe      installer (Start menu entry, uninstaller)
#   Intertext-<v>-windows-portable.zip   intertext.exe
#   Intertext-<v>-linux-amd64.deb        Ubuntu/Debian package (installs WebKitGTK too)
#   Intertext-<v>-linux-x86_64.zip       the Linux program on its own
#   Intertext-<v>-godot-addon.zip        addons/intertext with the apps in bin/
#   Intertext-<v>-asset-store.zip        addons/intertext without programs, for the Godot Asset Store
#   Intertext-<v>-demo.zip               the demo Godot project with the addon and the apps
#   SHA256SUMS.txt                       checksums (the addon checks its downloads against these)
param(
    [string]$Out = "release",
    [string]$WindowsExe = "",
    [string]$Installer = "",
    [string]$LinuxBinary = "",
    [string]$Deb = ""
)
$ErrorActionPreference = "Stop"

$root = Split-Path $PSScriptRoot -Parent
$version = (Get-Content (Join-Path $root "package.json") -Raw | ConvertFrom-Json).version
if (-not $WindowsExe) {
    $local = Join-Path $root "target/release/intertext.exe"
    if (Test-Path $local) { $WindowsExe = $local }
}
if (-not $Installer) {
    $found = Get-ChildItem (Join-Path $root "target/release/bundle/nsis") -Filter "*.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) { $Installer = $found.FullName }
}
if (-not $WindowsExe -and -not $LinuxBinary) { throw "No app to pack: build it first (npm run app:release)." }

$out = Join-Path $root $Out
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
$stage = Join-Path $out "stage"
New-Item -ItemType Directory -Force $stage | Out-Null
$license = Join-Path $root "LICENSE"

Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

# Zips every file under $source with "/" separators (Compress-Archive in Windows PowerShell writes "\",
# which other systems and Godot's asset installer cannot read).
function New-Zip([string]$source, [string]$zip) {
    $source = (Resolve-Path $source).Path.TrimEnd([char]92, [char]47)
    $stream = [IO.File]::Open($zip, [IO.FileMode]::Create)
    $archive = New-Object IO.Compression.ZipArchive($stream, [IO.Compression.ZipArchiveMode]::Create)
    try {
        Get-ChildItem $source -Recurse -File -Force | ForEach-Object {
            $name = $_.FullName.Substring($source.Length + 1).Replace([char]92, [char]47)
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $_.FullName, $name, [IO.Compression.CompressionLevel]::Optimal) | Out-Null
        }
    }
    finally {
        $archive.Dispose()
        $stream.Dispose()
    }
}

function New-Dir([string]$path) {
    New-Item -ItemType Directory -Force $path | Out-Null
    return $path
}

# The apps go into an addon's bin/; .gdignore keeps Godot from importing or exporting them with a game.
function Add-Apps([string]$addonDir) {
    $bin = New-Dir (Join-Path $addonDir "bin")
    if ($WindowsExe) { Copy-Item $WindowsExe (Join-Path $bin "intertext.exe") }
    if ($LinuxBinary) { Copy-Item $LinuxBinary (Join-Path $bin "intertext") }
    Set-Content -Path (Join-Path $bin ".gdignore") -Value "" -NoNewline
}

function Copy-Addon([string]$target) {
    New-Dir (Split-Path $target -Parent) | Out-Null
    Copy-Item -Recurse (Join-Path $root "godot/addons/intertext") $target
    Copy-Item $license $target
    $bin = Join-Path $target "bin"
    if (Test-Path $bin) { Remove-Item -Recurse -Force $bin }
}

# Windows
if ($WindowsExe) {
    $dir = New-Dir (Join-Path $stage "windows")
    Copy-Item $WindowsExe (Join-Path $dir "intertext.exe")
    Copy-Item $license $dir
    New-Zip $dir (Join-Path $out "Intertext-$version-windows-portable.zip")
}
if ($Installer) { Copy-Item $Installer (Join-Path $out "Intertext-$version-windows-setup.exe") }

# Linux
if ($LinuxBinary) {
    $dir = New-Dir (Join-Path $stage "linux")
    Copy-Item $LinuxBinary (Join-Path $dir "intertext")
    Copy-Item $license $dir
    New-Zip $dir (Join-Path $out "Intertext-$version-linux-x86_64.zip")
}
if ($Deb) { Copy-Item $Deb (Join-Path $out "Intertext-$version-linux-amd64.deb") }

# Godot addon with the apps
$addonRoot = Join-Path $stage "addon"
Copy-Addon (Join-Path $addonRoot "addons/intertext")
Add-Apps (Join-Path $addonRoot "addons/intertext")
New-Zip $addonRoot (Join-Path $out "Intertext-$version-godot-addon.zip")

# Godot Asset Store: the addon without programs (the store does not take executables; the addon downloads the
# app from this release when the writer asks)
$storeRoot = Join-Path $stage "store"
Copy-Addon (Join-Path $storeRoot "addons/intertext")
New-Zip $storeRoot (Join-Path $out "Intertext-$version-asset-store.zip")

# Demo project with the addon and the apps
$demo = Join-Path $stage "demo/intertext-demo"
New-Dir (Split-Path $demo -Parent) | Out-Null
Copy-Item -Recurse (Join-Path $root "godot") $demo
foreach ($skip in @(".godot", "tests")) {
    $p = Join-Path $demo $skip
    if (Test-Path $p) { Remove-Item -Recurse -Force $p }
}
Copy-Item $license $demo
Copy-Item $license (Join-Path $demo "addons/intertext")
Add-Apps (Join-Path $demo "addons/intertext")
New-Zip (Split-Path $demo -Parent) (Join-Path $out "Intertext-$version-demo.zip")

Remove-Item -Recurse -Force $stage

# Checksums, in the format sha256sum reads
$sums = Get-ChildItem $out -File | Sort-Object Name | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
}
[IO.File]::WriteAllText((Join-Path $out "SHA256SUMS.txt"), (($sums -join "`n") + "`n"))

Get-ChildItem $out | ForEach-Object { "{0,-45} {1,12:N0} bytes" -f $_.Name, $_.Length }
