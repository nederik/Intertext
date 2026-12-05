# Rebuilds src-tauri/icons/icon.ico from src-tauri/icons/icon.png in the classic layout Windows
# reads everywhere: 32-bit BMP entries for 16-64 px (Explorer and the taskbar can show PNG-only
# small entries as blank) plus a PNG entry for 256 px. `tauri icon` writes PNG-only entries.

Add-Type -AssemblyName System.Drawing
$icons = Join-Path $PSScriptRoot "..\src-tauri\icons"
$src = [System.Drawing.Image]::FromFile((Resolve-Path (Join-Path $icons "icon.png")))

function Resize([int]$size) {
  $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
  $g.Clear([System.Drawing.Color]::Transparent)
  $g.DrawImage($src, 0, 0, $size, $size)
  $g.Dispose()
  return $bmp
}

function DibEntry([System.Drawing.Bitmap]$bmp) {
  $w = $bmp.Width; $h = $bmp.Height
  $rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
  $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $stride = $data.Stride
  $raw = New-Object byte[] ($stride * $h)
  [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $raw, 0, $raw.Length)
  $bmp.UnlockBits($data)
  $ms = New-Object System.IO.MemoryStream
  $bw = New-Object System.IO.BinaryWriter $ms
  $maskRow = [int]([Math]::Ceiling($w / 32.0) * 4)
  # BITMAPINFOHEADER: height is doubled (XOR image + AND mask)
  $bw.Write([int]40); $bw.Write([int]$w); $bw.Write([int]($h * 2)); $bw.Write([int16]1); $bw.Write([int16]32)
  $bw.Write([int]0); $bw.Write([int]($w * $h * 4 + $maskRow * $h)); $bw.Write([int]0); $bw.Write([int]0); $bw.Write([int]0); $bw.Write([int]0)
  for ($y = $h - 1; $y -ge 0; $y--) { $bw.Write($raw, $y * $stride, $w * 4) }  # bottom-up BGRA
  $bw.Write((New-Object byte[] ($maskRow * $h)))                                  # empty AND mask (alpha is used)
  $bw.Flush()
  return ,$ms.ToArray()
}

$entries = @()
foreach ($s in 16, 24, 32, 48, 64) { $entries += ,@($s, (DibEntry (Resize $s))) }
$png = New-Object System.IO.MemoryStream
(Resize 256).Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
$entries += ,@(256, $png.ToArray())

$out = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter $out
$bw.Write([int16]0); $bw.Write([int16]1); $bw.Write([int16]$entries.Count)
$offset = 6 + 16 * $entries.Count
foreach ($e in $entries) {
  $size = $e[0]; $bytes = $e[1]
  $bw.Write([byte]($(if ($size -ge 256) { 0 } else { $size }))); $bw.Write([byte]($(if ($size -ge 256) { 0 } else { $size })))
  $bw.Write([byte]0); $bw.Write([byte]0); $bw.Write([int16]1); $bw.Write([int16]32)
  $bw.Write([int]$bytes.Length); $bw.Write([int]$offset)
  $offset += $bytes.Length
}
foreach ($e in $entries) { $bw.Write($e[1]) }
$bw.Flush()
$src.Dispose()
[System.IO.File]::WriteAllBytes((Join-Path (Resolve-Path $icons) "icon.ico"), $out.ToArray())
"icon.ico written ($($out.Length) bytes)"
