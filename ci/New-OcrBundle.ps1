param([Parameter(Mandatory=$true)][string]$Destination, [switch]$RuntimeOnly)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$dir = (New-Item -ItemType Directory -Path $Destination -Force).FullName
$runtime = (New-Item -ItemType Directory -Path (Join-Path $dir 'runtime') -Force).FullName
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
# Ship one CPU + DirectML runtime next to the EXE in both editions. Do not
# duplicate it in the embedded model archive or replace users' RC1 files.
function Expand-FoxGlossRuntime([string]$Package, [string]$Version, [long]$Size, [string]$Hash, [hashtable]$Entries) {
    $file = "$Package.$Version.nupkg"
    Get-FoxGlossArtifact "https://api.nuget.org/v3-flatcontainer/$Package/$Version/$file" "$dir/$file" $Size $Hash
    $archive = [IO.Compression.ZipFile]::OpenRead("$dir/$file")
    try {
        foreach ($entry in $Entries.GetEnumerator()) {
            [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry($entry.Key), "$runtime/$($entry.Value)", $true)
        }
    } finally { $archive.Dispose() }
}
Expand-FoxGlossRuntime 'microsoft.ml.onnxruntime.directml' '1.24.4' 12458649 '57e9f11b73437bef7a309496135d4c1f96b1a8e9ddba60013fa27bfc1d788681' @{
    'runtimes/win-x64/native/onnxruntime.dll' = 'onnxruntime.dll'
    'runtimes/win-x64/native/onnxruntime_providers_shared.dll' = 'onnxruntime_providers_shared.dll'
    'ThirdPartyNotices.txt' = 'ThirdPartyNotices.txt'
}
Expand-FoxGlossRuntime 'microsoft.ai.directml' '1.15.4' 202292617 '4e7cb7ddce8cf837a7a75dc029209b520ca0101470fcdf275c1f49736a3615b9' @{
    'bin/x64-win/DirectML.dll' = 'DirectML.dll'
    'LICENSE.txt' = 'DirectML-LICENSE.txt'
    'ThirdPartyNotices.txt' = 'DirectML-ThirdPartyNotices.txt'
}
Confirm-FoxGlossArtifact "$runtime/onnxruntime.dll" 17328152 'e7eedec6a6f26dc39dc948276a75ef6d2bee3fff944d874ceed0bbd3b97bff40'
Confirm-FoxGlossArtifact "$runtime/onnxruntime_providers_shared.dll" 22040 '265c8daf29637cb259cac8be9f08f2cd45f3883f0f0e4949cbfddd5b4cbec3b6'
Confirm-FoxGlossArtifact "$runtime/DirectML.dll" 18527776 '9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1'
Write-Output "ORT_DYLIB_PATH=$runtime/onnxruntime.dll"
if ($RuntimeOnly) { return }

$files = (New-Item -ItemType Directory -Path (Join-Path $dir 'models') -Force).FullName
$base='https://github.com/GreatV/oar-ocr/releases/download/v0.3.0'
Get-FoxGlossArtifact "$base/pp-ocrv5_mobile_det.onnx" "$files/pp-ocrv5_mobile_det.onnx" 4826518 '1eb7b4f7ab657ebd1c66d5f79bca7497f29768a2e3c15e52daecbba1a8e4a039'
Get-FoxGlossArtifact "$base/pp-ocrv5_mobile_rec.onnx" "$files/pp-ocrv5_mobile_rec.onnx" 16562373 '243a0f06d826761323e9045e9b113ab2c191c3aa50565585e628300b8eda0224'
Get-FoxGlossArtifact "$base/ppocrv5_dict.txt" "$files/ppocrv5_dict.txt" 74012 'd1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b'
$zip = Join-Path $dir 'paddle-bundle.zip'
$inputs = @("pp-ocrv5_mobile_det.onnx","pp-ocrv5_mobile_rec.onnx","ppocrv5_dict.txt")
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
