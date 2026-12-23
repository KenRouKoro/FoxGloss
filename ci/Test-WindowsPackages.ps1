#Requires -Version 7.0
# Run in a clean Windows test account. Installs and removes both packages without starting the app.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Manifest,
    [string]$UpgradeManifest
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'Programs\FoxGloss'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'FoxGloss.lnk'
$msiKey = 'HKCU:\Software\FoxDenLab\FoxGloss'
$nsisKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FoxGloss'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runName = 'FoxGloss.Desktop'
$command = '"' + $root + '\FoxGloss.exe"'
$other = '"' + $root + '\other\FoxGloss.exe"'
$marker = Join-Path $root 'keep-user-file.txt'

function Get-LoginCommand {
    (Get-Item -LiteralPath $runKey -ErrorAction Ignore)?.GetValue($runName)
}
function Confirm-CleanAccount {
    foreach ($item in @($root, $menu, $msiKey, $nsisKey)) {
        if (Test-Path -LiteralPath $item) { throw "Existing FoxGloss installation or shortcut at $item" }
    }
    if ($null -ne (Get-LoginCommand)) { throw 'Existing FoxGloss login command' }
}
function Get-Packages([string]$Path) {
    $path = (Resolve-Path -LiteralPath $Path).Path
    $base = $path -replace '-SHA256SUMS\.txt$', ''
    $files = @("$base.zip", "$base.msi", "$base-setup.exe")
    $lines = @(Get-Content -LiteralPath $path)
    if ($lines.Count -ne 3) { throw "Unexpected checksum manifest $path" }
    foreach ($file in $files) {
        $expected = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash + '  ' + (Split-Path $file -Leaf)
        if ($lines -notcontains $expected) { throw "SHA-256 mismatch for $file" }
    }
    $archive = [IO.Compression.ZipFile]::OpenRead($files[0])
    $hashes = @{}
    try {
        foreach ($entry in $archive.Entries) {
            $stream = $entry.Open()
            try {
                $hashes[$entry.FullName.Replace('/','\')] = (Get-FileHash -InputStream $stream).Hash
            } finally { $stream.Dispose() }
        }
    } finally { $archive.Dispose() }
    if (!$hashes['FoxGloss.exe'] -or !$hashes['LICENSE']) { throw 'Incomplete portable ZIP' }
    Write-Host "Verified package checksums and $($hashes.Count) payload files for $(Split-Path $base -Leaf)"
    @{ Msi = $files[1]; Nsis = $files[2]; Hashes = $hashes }
}
function Invoke-Setup([string]$File, [string]$Arguments, [int]$Expected = 0) {
    $result = Start-Process -FilePath $File -ArgumentList $Arguments -Wait -PassThru -WindowStyle Hidden
    if ($result.ExitCode -ne $Expected) { throw "$File $Arguments returned $($result.ExitCode), expected $Expected" }
}
function Confirm-Installation($Package, [string]$Kind) {
    $key, $property = if ($Kind -eq 'Msi') { $msiKey, 'MsiInstallLocation' } else { $nsisKey, 'InstallLocation' }
    $location = Get-ItemPropertyValue -LiteralPath $key -Name $property
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
    if (($location.TrimEnd('\') -ne $root) -or ($shortcut.TargetPath -ne "$root\FoxGloss.exe")) {
        throw "Unexpected $Kind install location or shortcut"
    }
    foreach ($name in $Package.Hashes.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $root $name)).Hash -ne $Package.Hashes[$name]) {
            throw "$Kind installed the wrong $name"
        }
    }
    if ((Test-Path -LiteralPath "$root\licenses\ThirdPartyNotices.txt") -ne $Package.Hashes.ContainsKey('licenses\ThirdPartyNotices.txt')) {
        throw 'Incorrect offline notices'
    }
    Write-Host "$Kind installed the same files as the portable ZIP"
}
function Remove-Installation($Package, [string]$Kind) {
    if ($Kind -eq 'Msi') {
        Invoke-Setup msiexec.exe ('/x "' + $Package.Msi + '" /qn /norestart')
    } else {
        Invoke-Setup "$root\Uninstall.exe" '/S'
    }
}

Confirm-CleanAccount
$packages = @(Get-Packages $Manifest)
if ($UpgradeManifest) { $packages += Get-Packages $UpgradeManifest }
if (!(Test-Path -LiteralPath $runKey)) { New-Item -Path $runKey -Force | Out-Null }
foreach ($kind in 'Msi','Nsis') {
    $installed = $null
    try {
        foreach ($package in $packages) {
            if ($kind -eq 'Msi') {
                Invoke-Setup msiexec.exe ('/i "' + $package.Msi + '" /qn /norestart')
            } else {
                Invoke-Setup $package.Nsis '/S'
            }
            $installed = $package
            Confirm-Installation $installed $kind
            if (Test-Path -LiteralPath $marker) {
                if ((Get-LoginCommand) -ne $command) { throw "$kind lost login on upgrade" }
            } else {
                Set-Content -LiteralPath $marker -Value 'user data'
                New-ItemProperty -LiteralPath $runKey -Name $runName -Value $command | Out-Null
            }
        }
        if ($kind -eq 'Msi') {
            Invoke-Setup $installed.Nsis '/S' 1
        } else {
            Invoke-Setup msiexec.exe ('/i "' + $installed.Msi + '" /qn /norestart') 1603
        }
        Confirm-Installation $installed $kind
        Write-Host "$kind blocked the other installer"
        Remove-Installation $installed $kind
        $installed = $null
        if ((Get-LoginCommand) -or (Get-Content -LiteralPath $marker) -ne 'user data') {
            throw "$kind did not clean up its login entry or preserve user data"
        }
        Remove-Item -LiteralPath $marker
        if (Get-ChildItem -LiteralPath $root -Force) { throw "$kind left installed files behind" }
        [IO.Directory]::Delete($root)
        Confirm-CleanAccount

        # A portable copy's login command must survive uninstall.
        if ($kind -eq 'Msi') {
            Invoke-Setup msiexec.exe ('/i "' + $package.Msi + '" /qn /norestart')
        } else {
            Invoke-Setup $package.Nsis '/S'
        }
        $installed = $package
        New-ItemProperty -LiteralPath $runKey -Name $runName -Value $other | Out-Null
        Remove-Installation $installed $kind
        $installed = $null
        if ((Get-LoginCommand) -ne $other) { throw "$kind removed another login command" }
        Write-Host "$kind passed uninstall and login ownership checks"
    } finally {
        if ((Get-LoginCommand) -in @($command, $other)) {
            Remove-ItemProperty -LiteralPath $runKey -Name $runName
        }
        if ($installed) { Remove-Installation $installed $kind }
        if ((Test-Path -LiteralPath $marker) -and (Get-Content -LiteralPath $marker) -eq 'user data') {
            Remove-Item -LiteralPath $marker
            if (!(Get-ChildItem -LiteralPath $root -Force)) { [IO.Directory]::Delete($root) }
        }
    }
    Confirm-CleanAccount
}
