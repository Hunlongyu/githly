#requires -Version 7.3
param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [AllowEmptyString()][string]$Notes = '',
    [switch]$SkipInstaller,
    [string]$Repository = 'Hunlongyu/githly'
)
$ErrorActionPreference = 'Stop'
$directoryPath = (Resolve-Path -LiteralPath $Directory).Path
$assets = [ordered]@{ 'windows-x86_64' = 'windows-x64.exe' }
if (-not $SkipInstaller) {
    $assets['windows-x86_64-inno'] = 'windows-x64-setup.exe'
}
$platforms = [ordered]@{}
foreach ($key in $assets.Keys) {
    $name = "Githly-$Version-$($assets[$key])"
    $file = Get-Item -LiteralPath (Join-Path $directoryPath $name)
    if ($file.Length -le 0) { throw "Empty update asset: $name" }
    $platforms[$key] = [ordered]@{
        url = "https://github.com/$Repository/releases/download/v$Version/$name"
        sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        size = $file.Length
    }
}
$manifest = [ordered]@{
    id = 'com.hunlongyu.githly'
    version = $Version
    notes = $Notes
    platforms = $platforms
}
$path = Join-Path $directoryPath 'latest.json'
$manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $path -Encoding utf8NoBOM
return $path
