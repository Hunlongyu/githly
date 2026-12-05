#requires -Version 7.3
param(
    [string]$Tag = '',
    [string]$Executable = '',
    [switch]$SkipInstaller,
    [string]$Repository = 'Hunlongyu/githly',
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location -LiteralPath $projectRoot
try {
    $offlineArgs = @(if ($Offline) { '--offline' })
    $metadata = cargo metadata --locked --no-deps --format-version 1 @offlineArgs | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
    $version = ($metadata.packages | Where-Object name -eq 'githly').version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a stable X.Y.Z Cargo version.' }
    if ($Tag -and $Tag -ne "v$version") { throw "Tag $Tag does not match Cargo version $version." }
    if (-not $Executable) {
        & "$PSScriptRoot/build-windows.ps1" -Offline:$Offline
        $Executable = Join-Path $metadata.target_directory 'x86_64-pc-windows-msvc\release\githly.exe'
    }
    $Executable = (Resolve-Path -LiteralPath $Executable).Path
    $output = Join-Path $projectRoot 'dist\release'
    New-Item -ItemType Directory -Path $output -Force | Out-Null
    $standalone = Join-Path $output "Githly-$version-windows-x64.exe"
    if ($Executable -ne $standalone) { Copy-Item -LiteralPath $Executable -Destination $standalone -Force }
    $zipName = "Githly-$version-windows-x64.zip"
    $tempZip = Join-Path $output ([IO.Path]::GetRandomFileName())
    try {
        $archive = [IO.Compression.ZipFile]::Open($tempZip, 'Create')
        try {
            $notices = Get-Content -LiteralPath 'assets\licenses\NSH-LICENSE-APACHE', 'assets\licenses\LUCIDE-LICENSE' -Raw -Encoding utf8
            $archive.Comment = $notices -join [Environment]::NewLine
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $standalone, 'Githly.exe') | Out-Null
        } finally { $archive.Dispose() }
        [IO.File]::Move($tempZip, (Join-Path $output $zipName), $true)
    } finally { [IO.File]::Delete($tempZip) }
    $files = @($standalone, (Join-Path $output $zipName))
    $sections = (Get-Content -LiteralPath 'CHANGELOG.md' -Encoding utf8 -Raw) -split '(?m)^## '
    $section = $sections | Where-Object { $_.StartsWith("v$version · ") } | Select-Object -First 1
    $notes = if ($section) { ($section -split "\n", 2)[1].Trim() } else { '' }
    function Write-UpdateManifest([string]$Asset, [string]$ManifestName) {
        $package = Get-Item -LiteralPath (Join-Path $output $Asset)
        $manifest = @{
            version = $version
            notes_url = "https://github.com/$Repository/releases/tag/v$version"
            notes = $notes
            installer = @{
                url = "https://github.com/$Repository/releases/download/v$version/$Asset"
                sha256 = (Get-FileHash -LiteralPath $package.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
                size = $package.Length
            }
        }
        $path = Join-Path $output $ManifestName
        $manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $path -Encoding utf8NoBOM
        return $path
    }
    $files += Write-UpdateManifest $zipName 'update-windows-x64-portable.json'
    if (-not $SkipInstaller) {
        $compiler = Get-Command ISCC.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1
        if (-not $compiler -and (Test-Path -LiteralPath (Join-Path $projectRoot 'target\tools\inno-6.7.4\ISCC.exe'))) {
            $compiler = Join-Path $projectRoot 'target\tools\inno-6.7.4\ISCC.exe'
        }
        if (-not $compiler) { $compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe' }
        if (-not (Test-Path -LiteralPath $compiler)) { throw 'Run scripts/install-inno.ps1 or add Inno Setup 6 ISCC.exe to PATH.' }
        & $compiler "/DAppVersion=$version" "/DSourceExe=$standalone" "/DOutputPath=$output" 'installer\githly.iss'
        if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }
        $installerName = "Githly-$version-windows-x64-setup.exe"
        $installer = Join-Path $output $installerName
        $files += $installer
        $files += Write-UpdateManifest $installerName 'update.json'
    }
    $files += & "$PSScriptRoot/write-update-feed.ps1" -Directory $output -Version $version -Notes $notes -Repository $Repository -SkipInstaller:$SkipInstaller
    $lines = $files | ForEach-Object { '{0}  {1}' -f (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($_) }
    $lines | Set-Content -LiteralPath (Join-Path $output 'SHA256SUMS.txt') -Encoding utf8NoBOM
    Write-Output "Packaged Githly $version in $output"
} finally { Pop-Location }
