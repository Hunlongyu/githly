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
    $crates = @(
        @{
            name = 'nsh-platform-windows'; file = 'src/app.rs'
            original = '3a59f6690e3a277629c21fd65d2f80157c99bcef79f7fedcd91b58896db40c40'
            patched = 'd91eb5712e47679568af3a7758c5bf9aad4b3c6a8b31da699f13c9aef3d2f24e'
            checksum = '76fed6ee6b77aa72449c53a35898278e17a16a913e012b045fee2fcd3c259b87'
        }
        @{
            name = 'nsh-engine'; file = 'src/lib.rs'
            original = '685b325cf08d0a80bfb95ff0b0fbe3295badcbae4ea71b4e960b0d70e96ccb11'
            patched = 'a554cca7ad51c35ed2344b7e30dcf0c7c6f7c3dfcbee0867bf00f67253130ee3'
            checksum = 'aea589dc4582b5fee191295d276443af28f0175584bcf0165bc05dd1aa782c9e'
        }
    )
    $cache = [IO.Directory]::CreateDirectory((Join-Path $projectRoot 'target/nsh-host')).FullName
    $localLock = [IO.File]::ReadAllText((Join-Path $projectRoot 'Cargo.lock'))
    $cargoConfig = @()
    foreach ($crate in $crates) {
        $name = $crate.name
        $package = @($packages | Where-Object { $_.name -eq $name })
        if ($package.Count -ne 1 -or $package[0].version -ne '0.8.1' -or $package[0].source -notlike 'registry+*') {
            throw "Review the Githly patch for the new $name dependency."
        }
        $source = Split-Path -LiteralPath $package[0].manifest_path
        $directory = Join-Path $cache ("$name-0.8.1-" + $crate.patched.Substring(0, 12))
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
        $entry = '(?m)^(name = "{0}"\r?\nversion = "0\.8\.1"\r?\n)source = "registry\+https://github\.com/rust-lang/crates\.io-index"\r?\nchecksum = "{1}"\r?\n' -f [regex]::Escape($name), $crate.checksum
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
