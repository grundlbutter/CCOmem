# Builds what a release of CCOmem holds, with one command, in Windows PowerShell 5.1:
#
#     powershell -NoProfile -ExecutionPolicy Bypass -File tools\build-release.ps1
#
# It writes ccomem-setup.exe and SHA256SUMS.txt into target\release-out. It installs nothing,
# starts none of the programs it builds, and publishes nothing. docs/BUILDING.md, section 4,
# says more.

param(
    # Leaves out the three checks (layout, warnings, tests).
    [switch] $SkipChecks,
    # Builds although the work folder has changes that no commit holds. If it has any, the
    # name of the setup program says "dirty".
    [switch] $AllowDirty
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

# The one place that names the toolchain.
$Toolchain = 'stable-x86_64-pc-windows-gnu'

# The three programs that setup carries, in the order in which it lists them.
$Carried = @('ccomem-reader.exe', 'ccomem.exe', 'ccomemw.exe')

$Root = Split-Path -Parent $PSScriptRoot
$Target = Join-Path $Root 'target'

# PowerShell goes on after a program that failed, so the status is looked at each time.
function Invoke-Cargo([string[]] $Words) {
    Write-Host "cargo $($Words -join ' ')"
    & cargo "+$Toolchain" @Words
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($Words[0]) failed with status $LASTEXITCODE."
    }
}

function Invoke-Git([string[]] $Words) {
    $said = & git -C $Root @Words
    if ($LASTEXITCODE -ne 0) {
        throw "git $($Words[0]) failed with status $LASTEXITCODE."
    }
    return $said
}

function New-EmptyFolder([string] $Name) {
    $folder = Join-Path $Target $Name
    if (Test-Path -LiteralPath $folder) {
        Remove-Item -LiteralPath $folder -Recurse -Force
    }
    return (New-Item -ItemType Directory -Path $folder -Force).FullName
}

function Get-Sha256([string] $Path) {
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = $sha256.ComputeHash([System.IO.File]::ReadAllBytes($Path))
    } finally {
        $sha256.Dispose()
    }
    return [System.BitConverter]::ToString($hash).Replace('-', '').ToLowerInvariant()
}

$status = 0
$before = @{}
foreach ($name in @('CCOMEM_PAYLOAD', 'CARGO_BUILD_TARGET', 'CARGO_TARGET_DIR')) {
    $before[$name] = [System.Environment]::GetEnvironmentVariable($name)
    # A build that is not told otherwise ends up in target\release, and setup carries nothing.
    [System.Environment]::SetEnvironmentVariable($name, $null)
}
Push-Location -LiteralPath $Root
try {
    # 1. What is built is what a commit holds.
    $commit = Invoke-Git @('rev-parse', 'HEAD')
    $dirty = [bool] (Invoke-Git @('status', '--porcelain'))
    if ($dirty -and -not $AllowDirty) {
        throw 'The work folder has changes that no commit holds. Commit them, or use -AllowDirty.'
    }

    # 2. The three checks.
    if (-not $SkipChecks) {
        Invoke-Cargo @('fmt', '--all', '--', '--check')
        Invoke-Cargo @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
        Invoke-Cargo @('test', '--workspace', '--locked')
    }

    # 3. The three programs that setup carries.
    $built = Join-Path $Target 'release'
    Invoke-Cargo @('build', '--release', '--locked', '--package', 'ccomem-reader', '--bin', 'ccomem-reader')
    Invoke-Cargo @('build', '--release', '--locked', '--package', 'ccomem-app', '--bin', 'ccomem', '--bin', 'ccomemw')

    # 4. Those three, and nothing else, in a folder of their own.
    $payload = New-EmptyFolder 'release-carried'
    foreach ($name in $Carried) {
        Copy-Item -LiteralPath (Join-Path $built $name) -Destination $payload
    }

    # 5. The setup program. Its build script takes the three files from the folder named here.
    [System.Environment]::SetEnvironmentVariable('CCOMEM_PAYLOAD', $payload)
    Invoke-Cargo @('build', '--release', '--locked', '--package', 'ccomem-setup', '--bin', 'ccomem-setup')

    # 6. What a release holds.
    $out = New-EmptyFolder 'release-out'
    $setup = 'ccomem-setup.exe'
    if ($dirty) {
        $setup = 'ccomem-setup-dirty.exe'
    }
    Copy-Item -LiteralPath (Join-Path $built 'ccomem-setup.exe') -Destination (Join-Path $out $setup)
    $lines = @("$(Get-Sha256 (Join-Path $out $setup))  $setup")
    foreach ($name in $Carried) {
        $lines += "$(Get-Sha256 (Join-Path $payload $name))  $name"
    }
    $text = ($lines -join "`n") + "`n"
    [System.IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), $text, [System.Text.Encoding]::ASCII)

    # 7. What was made, and of what.
    Write-Host ''
    Write-Host $text
    if ($dirty) {
        Write-Host "Built from commit $commit and changes that no commit holds."
    } else {
        Write-Host "Built from commit $commit."
    }
    Write-Host 'The files are in target\release-out.'
} catch {
    Write-Host "The release was not built: $($_.Exception.Message)"
    $status = 1
} finally {
    Pop-Location
    foreach ($name in $before.Keys) {
        [System.Environment]::SetEnvironmentVariable($name, $before[$name])
    }
}
exit $status
