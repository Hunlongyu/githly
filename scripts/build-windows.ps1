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
    $nshVersion = '0.10.0'
    $crates = @(
        @{
            name = 'nsh-platform-windows'; file = 'src/app.rs'
            original = '55653365cdec8883db4ff115c50fe8066302a528d74a33fb28f530a98053ce30'
            patched = '8c168bc3363c3f99c2e284bc6ab95036e6772b3c8b8a8da70a46b234bfacc6eb'
            checksum = 'aa9c034ca5fdfe3f6316ee28d6ccb55c71decd9761be2630b4ca78aba1452420'
        }
        @{
            name = 'nsh-engine'; file = 'src/lib.rs'
            original = '4edba1843d25f9928a5f90070b0071e9e4afbcf776c5e3e6a70c4d6ef1e019f1'
            patched = 'b3b7a0ba98308af7805b4727880aff7a2a7b322b4d961a36483f11e2a0c40b68'
            checksum = '61828048a67014c0ff854e3ec5ea7d4abffba072f3269fab69490428047a93e5'
        }
    )
    # rust-cache prunes source files under target but can restore their empty
    # directories. Keep the patched sources outside its cache on Actions.
    $cachePath = if ($env:GITHUB_ACTIONS -eq 'true') { 'dist/nsh-host' } else { 'target/nsh-host' }
    $cache = [IO.Directory]::CreateDirectory((Join-Path $projectRoot $cachePath)).FullName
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
