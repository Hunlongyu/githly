#requires -Version 7.3
param(
    [ValidateSet('Build', 'Test', 'Prepare')]
    [string]$Mode = 'Build',
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location -LiteralPath $projectRoot
try {
    $offlineArgs = @(if ($Offline) { '--offline' })
    $metadata = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc @offlineArgs
    if ($LASTEXITCODE) { throw 'Could not resolve the locked Windows dependencies.' }
    $packages = ($metadata | ConvertFrom-Json).packages
    $nshVersion = '0.9.0'
    $crates = @(
        @{
            name = 'nsh-platform-windows'; file = 'src/app.rs'
            original = '546a8c8b409f0054dc448b5ee122b7f7ebe37e3e79e8069931dca5c7d1e14ec3'
            patched = '91dce8585d9ce8d3b839252607f88c11e67e2a10ee594defc99652f73cd0d215'
            checksum = 'cc4854f4c7d23fa6d0633adafcb60abbeeb3c626470ae142f008a3dc2018c999'
        }
        @{
            name = 'nsh-engine'; file = 'src/lib.rs'
            original = '9e79e87b6cdbf81814cd942c36df2ba4fc9b65ceb063c442b5b24ff0a1316b5e'
            patched = '6ac3f4cbc0327cbb23e021fce1068f707a8d2cb947f44b0bc45e5cac195e26a9'
            checksum = '519774552341f7d9a400e0d23448dd8af9f888209a1e91c884a80f0550979aa7'
        }
    )
    $cache = [IO.Directory]::CreateDirectory((Join-Path $projectRoot 'target/nsh-host')).FullName
    $localLock = [IO.File]::ReadAllText((Join-Path $projectRoot 'Cargo.lock'))
    $cargoConfig = @()
    foreach ($crate in $crates) {
        $name = $crate.name
        $package = @($packages | Where-Object { $_.name -eq $name })
        if ($package.Count -ne 1 -or $package[0].version -ne $nshVersion -or $package[0].source -notlike 'registry+*') {
            throw "Review the Githly patch for the new $name dependency."
        }
        $source = Split-Path -LiteralPath $package[0].manifest_path
        $directory = Join-Path $cache ("$name-$nshVersion-" + $crate.patched.Substring(0, 12))
        if (!(Test-Path -LiteralPath $directory)) {
            if ((Get-FileHash -LiteralPath (Join-Path $source $crate.file)).Hash -ne $crate.original) {
                throw "The original $name source differs from the pinned release."
            }
            $staging = Join-Path $cache ([Guid]::NewGuid().ToString('N'))
            try {
                Copy-Item -LiteralPath $source -Destination $staging -Recurse
                $relative = [IO.Path]::GetRelativePath($projectRoot, $staging).Replace('\', '/')
                git -c core.autocrlf=false apply "--directory=$relative" "$PSScriptRoot/nsh/$name.patch"
                if ($LASTEXITCODE -or (Get-FileHash -LiteralPath (Join-Path $staging $crate.file)).Hash -ne $crate.patched) {
                    throw "Patch validation failed for $name."
                }
                if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($staging)) -ne $cache -or
                    [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($directory)) -ne $cache) { throw 'Invalid build cache directory.' }
                try { [IO.Directory]::Move($staging, $directory) }
                catch [IO.IOException] { if (!(Test-Path -LiteralPath $directory)) { throw } }
            } finally {
                if (Test-Path -LiteralPath $staging) {
                    if ((Resolve-Path -LiteralPath $staging).Path -ne (Join-Path $cache ([IO.Path]::GetFileName($staging)))) { throw 'Invalid staging directory.' }
                    Remove-Item -LiteralPath $staging -Recurse -Force
                }
            }
        }
        if ((Get-FileHash -LiteralPath (Join-Path $directory $crate.file)).Hash -ne $crate.patched) {
            throw "Modified NSH source cache. Remove $directory and retry."
        }
        $cargoConfig += '--config', ("patch.crates-io.$name.path=" + (ConvertTo-Json $directory.Replace('\', '/') -Compress))
        # Local packages retain every dependency but have no registry source or checksum.
        $entry = '(?m)^(name = "{0}"\r?\nversion = "{1}"\r?\n)source = "registry\+https://github\.com/rust-lang/crates\.io-index"\r?\nchecksum = "{2}"\r?\n' -f [regex]::Escape($name), [regex]::Escape($nshVersion), $crate.checksum
        if ([regex]::Matches($localLock, $entry).Count -ne 1) { throw "Unexpected $name in Cargo.lock." }
        $localLock = [regex]::Replace($localLock, $entry, '$1')
    }
    $lockHash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($localLock)))
    $lockDirectory = [IO.Directory]::CreateDirectory((Join-Path $cache $lockHash)).FullName
    $lockPath = Join-Path $lockDirectory 'Cargo.lock'
    if (!(Test-Path -LiteralPath $lockPath)) {
        $tempLock = Join-Path $lockDirectory ([Guid]::NewGuid().ToString('N'))
        try {
            [IO.File]::WriteAllText($tempLock, $localLock)
            try { [IO.File]::Move($tempLock, $lockPath) }
            catch [IO.IOException] { if (!(Test-Path -LiteralPath $lockPath)) { throw } }
        } finally { [IO.File]::Delete($tempLock) }
    }
    if ((Get-FileHash -LiteralPath $lockPath).Hash -ne $lockHash) { throw "Modified generated lockfile: $lockPath" }
    $cargoConfig += '--config', ('resolver.lockfile-path=' + (ConvertTo-Json $lockPath.Replace('\', '/') -Compress))
    switch ($Mode) {
        'Prepare' { return $cargoConfig }
        'Test'    { cargo @cargoConfig test --locked @offlineArgs -- --test-threads=1 }
        'Build'   { cargo @cargoConfig release-windows @offlineArgs }
    }
    if ($LASTEXITCODE) { throw "Windows $Mode failed with exit code $LASTEXITCODE." }
} finally { Pop-Location }
