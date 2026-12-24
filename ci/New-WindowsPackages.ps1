#Requires -Version 7.0
[CmdletBinding()]
param(
    [switch]$BundleOcr,
    [string]$Version = $env:FOXGLOSS_VERSION,
    [string]$OutputDirectory = "$PSScriptRoot/../dist/packages"
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$out = (New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
$cache = (New-Item -ItemType Directory -Force -Path "$root/target/installer-tools").FullName

function Expand-InstallerTool([string]$Url, [string]$Sha256, [string]$Destination) {
    $file = Join-Path $cache ([IO.Path]::GetFileName($Url))
    if (!(Test-Path -LiteralPath $file) -or (Get-FileHash -LiteralPath $file).Hash -ne $Sha256) {
        Invoke-WebRequest -Uri $Url -OutFile "$file.partial" -MaximumRetryCount 2 -RetryIntervalSec 3
        if ((Get-FileHash -LiteralPath "$file.partial").Hash -ne $Sha256) {
            throw "SHA-256 mismatch for $Url"
        }
        [IO.File]::Move("$file.partial", $file, $true)
    }
    [IO.Compression.ZipFile]::ExtractToDirectory($file, $Destination)
}

function Write-LicenseRtf([string]$Source, [string]$Target) {
    $text = [IO.File]::ReadAllText($Source).Replace('\','\\').Replace('{','\{').Replace('}','\}')
    $text = [regex]::Replace($text, '[^\x00-\x7f]', {
        param($m)
        $code = [int][char]$m.Value
        if ($code -ge 32768) { $code -= 65536 }
        "\u${code}?"
    })
    $text = $text -replace '\r?\n', "\par`n"
    [IO.File]::WriteAllText($Target, "{\rtf1\ansi\uc1{\fonttbl{\f0 Segoe UI;}}\f0\fs18 $text}", [Text.Encoding]::ASCII)
}

$previousBundle = $env:FOXGLOSS_PADDLE_BUNDLE
$previousVersion = $env:FOXGLOSS_VERSION
$work = (New-Item -ItemType Directory -Path (Join-Path $cache ([IO.Path]::GetRandomFileName()))).FullName
Push-Location $root
try {
    if ([string]::IsNullOrWhiteSpace($Version)) {
        $cargo = [IO.File]::ReadAllText("$root/Cargo.toml")
        if ($cargo -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
            throw 'Could not read [workspace.package].version from Cargo.toml'
        }
        $Version = $matches[1]
    }
    $Version = $Version.Trim()
    if ($Version -notmatch '^\d+\.\d+\.\d+(-(alpha|beta|rc)\.[1-9]\d*)?$') {
        throw "Invalid Windows Installer version: $Version"
    }
    $env:FOXGLOSS_VERSION = $Version

    $ocr = "$root/target/foxgloss-ocr"
    & "$PSScriptRoot/New-OcrBundle.ps1" -Destination $ocr -RuntimeOnly:(!$BundleOcr)
    if ($BundleOcr) { $env:FOXGLOSS_PADDLE_BUNDLE = "$ocr/paddle-bundle.zip" }
    $offline = !!$env:FOXGLOSS_PADDLE_BUNDLE
    if ($offline) {
        $env:FOXGLOSS_PADDLE_BUNDLE = (Resolve-Path -LiteralPath $env:FOXGLOSS_PADDLE_BUNDLE).Path
    }

    # Use Cargo's artifacts from this build, including its exact multi-size icon.
    $exe = $icon = $null
    cargo build --release --locked -p foxgloss-app --message-format=json-render-diagnostics | ForEach-Object {
        $item = ConvertFrom-Json -InputObject $_ -AsHashtable
        if ($item.reason -eq 'compiler-artifact' -and $item.target.name -eq 'foxgloss-app' -and $item.executable) {
            $exe = $item.executable
        }
        if ($item.reason -eq 'build-script-executed' -and (Test-Path -LiteralPath "$($item.out_dir)/foxgloss.ico")) {
            $icon = "$($item.out_dir)/foxgloss.ico"
        }
    }
    if ($LASTEXITCODE -or !$exe -or !$icon) { throw "Could not build the Windows application and icon" }
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
    $version = $info.ProductVersion
    $numeric = "$($info.FileMajorPart).$($info.FileMinorPart).$($info.FileBuildPart)"
    if ($version -ne $Version -or $info.FileMajorPart -gt 255 -or $info.FileMinorPart -gt 255) {
        throw "Invalid Windows Installer version: $version"
    }
    $name = "FoxGloss-$version-windows-x64"
    if ($offline) { $name += '-offline' }

    $stage = "$work/payload"
    $ui = (New-Item -ItemType Directory -Path "$stage/licenses/FoxUI-nsh" -Force).FullName
    Copy-Item -LiteralPath $exe -Destination "$stage/FoxGloss.exe"
    Copy-Item -LiteralPath 'LICENSE','README.md','README.zh-CN.md' -Destination $stage
    Copy-Item -Path 'licenses/*.txt' -Destination "$stage/licenses"
    Copy-Item -LiteralPath '../FoxUI-nsh/LICENSE','../FoxUI-nsh/licenses/GPL-3.0.txt' -Destination $ui
    Copy-Item -Path '../FoxUI-nsh/fonts/*-LICENSE.txt' -Destination $ui
    Copy-Item -LiteralPath '../FoxUI-nsh/icons/LICENSE' -Destination "$ui/GoogleMaterialIconsOutlined-LICENSE.txt"
    foreach ($file in 'onnxruntime.dll','onnxruntime_providers_shared.dll','DirectML.dll') {
        Copy-Item -LiteralPath "$ocr/runtime/$file" -Destination $stage
    }
    foreach ($file in 'ThirdPartyNotices.txt','DirectML-LICENSE.txt','DirectML-ThirdPartyNotices.txt') {
        Copy-Item -LiteralPath "$ocr/runtime/$file" -Destination "$stage/licenses"
    }
    Write-LicenseRtf "$stage/LICENSE" "$work/license.rtf"
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, "$work/$name.zip")

    Expand-InstallerTool 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' `
        '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31' "$work/wix"
    Expand-InstallerTool 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip' `
        'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8' "$work/nsis"

    $defines = @("-dVersion=$numeric", "-dPayload=$stage", "-dIcon=$icon", "-dLicenseRtf=$work/license.rtf")
    & "$work/wix/candle.exe" -nologo -arch x64 -wx @defines -out "$work/FoxGloss.wixobj" "$PSScriptRoot/windows/FoxGloss.wxs"
    if ($LASTEXITCODE) { throw "WiX compilation failed" }
    # Same-version rebuilds replace one another (ICE61). This is per-user only (ICE91).
    & "$work/wix/light.exe" -nologo -wx -sice:ICE61 -sice:ICE91 -ext WixUIExtension -cultures:en-us -out "$work/$name.msi" "$work/FoxGloss.wixobj"
    if ($LASTEXITCODE) { throw "MSI linking failed" }

    # Only delete files present in this exact package, never a recursive user directory.
    $files = Get-ChildItem -LiteralPath $stage -File -Recurse
    $size = [Math]::Ceiling(($files | Measure-Object Length -Sum).Sum / 1KB)
    $files | ForEach-Object {
        'Delete "$INSTDIR\' + [IO.Path]::GetRelativePath($stage, $_.FullName).Replace('$','$$') + '"'
    } | Set-Content -LiteralPath "$work/delete.nsh" -Encoding utf8BOM
    $defines = @("/DVERSION=$version", "/DNUMERIC=$numeric", "/DPAYLOAD=$stage", "/DICON=$icon", "/DLICENSE_RTF=$work\license.rtf",
                 "/DOUTPUT=$work\$name-setup.exe", "/DDELETE_FILES=$work\delete.nsh", "/DSIZE_KIB=$size")
    if ($offline) { $defines += '/DOFFLINE=1' }
    & "$work/nsis/nsis-3.13/makensis.exe" /INPUTCHARSET UTF8 /V2 /WX @defines "$PSScriptRoot/windows/FoxGloss.nsi"
    if ($LASTEXITCODE) { throw "NSIS compilation failed" }

    $artifacts = @("$name.zip", "$name.msi", "$name-setup.exe")
    $artifacts | ForEach-Object {
        Copy-Item -LiteralPath "$work/$_" -Destination $out -Force
        "$((Get-FileHash -LiteralPath "$out/$_").Hash.ToLowerInvariant())  $_"
    } | Set-Content -LiteralPath "$out/$name-SHA256SUMS.txt" -Encoding ascii
    Get-ChildItem -LiteralPath $out | Where-Object Name -In $artifacts | Select-Object Name, Length
} finally {
    Pop-Location
    $env:FOXGLOSS_PADDLE_BUNDLE = $previousBundle
    $env:FOXGLOSS_VERSION = $previousVersion
    if ((Split-Path (Resolve-Path -LiteralPath $work).Path -Parent) -eq $cache) {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
