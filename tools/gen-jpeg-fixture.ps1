# Generates the non-square JPEG used by image-orientation.rs with Windows GDI+.
# Writes base64 to stdout; no network, output files or additional packages.
Add-Type -AssemblyName System.Drawing
$bitmap = New-Object System.Drawing.Bitmap 24, 16
try {
    $colors = @(
        [System.Drawing.Color]::Red, [System.Drawing.Color]::Lime, [System.Drawing.Color]::Blue,
        [System.Drawing.Color]::Cyan, [System.Drawing.Color]::Magenta, [System.Drawing.Color]::Yellow
    )
    for ($y = 0; $y -lt 16; $y++) {
        for ($x = 0; $x -lt 24; $x++) {
            $index = [int][Math]::Floor($y / 8) * 3 + [int][Math]::Floor($x / 8)
            $bitmap.SetPixel($x, $y, $colors[$index])
        }
    }
    $codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
    $parameters = New-Object System.Drawing.Imaging.EncoderParameters 1
    $quality = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), ([long]100)
    $parameters.Param[0] = $quality
    $stream = New-Object System.IO.MemoryStream
    try {
        $bitmap.Save($stream, $codec, $parameters)
        [Console]::WriteLine([Convert]::ToBase64String($stream.ToArray()))
    } finally {
        $stream.Dispose()
        $parameters.Dispose()
    }
} finally {
    $bitmap.Dispose()
}
