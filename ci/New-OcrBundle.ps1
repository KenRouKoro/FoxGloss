param([Parameter(Mandatory=$true)][string]$Destination)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$dir = (New-Item -ItemType Directory -Path $Destination -Force).FullName
$files = (New-Item -ItemType Directory -Path (Join-Path $dir 'models') -Force).FullName
function Confirm-FoxGlossArtifact([string]$File, [long]$Size, [string]$Hash) {
    if ((Get-Item -LiteralPath $File).Length -ne $Size -or (Get-FileHash -Algorithm SHA256 -LiteralPath $File).Hash -ne $Hash) {
        throw "Hash or length mismatch for $File"
    }
    Write-Output "Verified $([System.IO.Path]::GetFileName($File)), $Size bytes"
}
function Get-FoxGlossArtifact([string]$Url, [string]$File, [long]$Size, [string]$Hash) {
    if (!(Test-Path -LiteralPath $File)) {
        Invoke-WebRequest -Uri $Url -OutFile "$File.partial" -ConnectionTimeoutSeconds 30 -OperationTimeoutSeconds 300 -MaximumRetryCount 2 -RetryIntervalSec 3
        Confirm-FoxGlossArtifact "$File.partial" $Size $Hash
        Move-Item -LiteralPath "$File.partial" -Destination $File
    } else {
        Confirm-FoxGlossArtifact $File $Size $Hash
    }
}
$base='https://github.com/GreatV/oar-ocr/releases/download/v0.3.0'
Get-FoxGlossArtifact "$base/pp-ocrv5_mobile_det.onnx" "$files/pp-ocrv5_mobile_det.onnx" 4826518 '1eb7b4f7ab657ebd1c66d5f79bca7497f29768a2e3c15e52daecbba1a8e4a039'
Get-FoxGlossArtifact "$base/pp-ocrv5_mobile_rec.onnx" "$files/pp-ocrv5_mobile_rec.onnx" 16562373 '243a0f06d826761323e9045e9b113ab2c191c3aa50565585e628300b8eda0224'
Get-FoxGlossArtifact "$base/ppocrv5_dict.txt" "$files/ppocrv5_dict.txt" 74012 'd1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b'
$ort = 'onnxruntime-win-x64-1.23.2'
Get-FoxGlossArtifact "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/$ort.zip" "$dir/$ort.zip" 78127794 '0b38df9af21834e41e73d602d90db5cb06dbd1ca618948b8f1d66d607ac9f3cd'
$archive=[System.IO.Compression.ZipFile]::OpenRead("$dir/$ort.zip")
try {
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry("$ort/lib/onnxruntime.dll"), "$files/onnxruntime.dll",$true)
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry("$ort/ThirdPartyNotices.txt"), "$dir/ThirdPartyNotices.txt",$true)
} finally {
    $archive.Dispose()
}
Confirm-FoxGlossArtifact "$files/onnxruntime.dll" 14186016 'dec964ab1ee36cc9b0ae247d13b376627992fc57dec0454354017ab8fd84f1ea'
$zip = Join-Path $dir 'paddle-bundle.zip'
$inputs = @("pp-ocrv5_mobile_det.onnx","pp-ocrv5_mobile_rec.onnx","ppocrv5_dict.txt","onnxruntime.dll")
$tempZip = Join-Path $dir ([System.IO.Path]::GetRandomFileName())
$archive = [System.IO.Compression.ZipFile]::Open($tempZip, [System.IO.Compression.ZipArchiveMode]::Create)
try{
    foreach($filename in $inputs) {
        $entry=$archive.CreateEntry($filename,[System.IO.Compression.CompressionLevel]::Optimal)
        $entry.LastWriteTime=[DateTimeOffset]::Parse("2020-01-01T00:00:00Z")
        $inputFile=[System.IO.File]::OpenRead((Join-Path $files $filename))
        $outputFile=$entry.Open()
        try{ $inputFile.CopyTo($outputFile) } finally { $outputFile.Dispose(); $inputFile.Dispose() }
    }
}finally{$archive.Dispose()}
[System.IO.File]::Move($tempZip, $zip, $true)
Write-Output "FOXGLOSS_PADDLE_BUNDLE=$zip"
Write-Output "FOXGLOSS_PADDLE_MODEL_DIR=$files"
Get-FileHash -LiteralPath $zip | Format-List Hash
