# Builds what a release of CCOmem holds, with one command, in Windows PowerShell 5.1:
#
#     powershell -NoProfile -ExecutionPolicy Bypass -File tools\build-release.ps1
#
# It writes ccomem-setup.exe and SHA256SUMS.txt into target\release-out. It installs nothing and
# publishes nothing. Of the programs it builds it starts one, the finished setup program, with
# the word "payload": that prints what setup carries, and ends. docs/BUILDING.md, section 4, says
# more.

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

# What it builds for: the toolchain's name without the channel.
$BuildFor = $Toolchain.Substring($Toolchain.IndexOf('-') + 1)

# Variables that change what cargo builds or where it puts it. They are taken away for the
# time of the build. CARGO_BUILD_JOBS only says how many things are done at once, and stays.
$Changing = '^(CCOMEM_PAYLOAD|RUSTC.*|RUSTFLAGS|RUSTDOCFLAGS|CARGO_INCREMENTAL|' +
    'CARGO_(BUILD|ENCODED|HOST|PROFILE|TARGET|UNSTABLE)_.*)$'

# The same in a settings file of cargo: the parts that change what is built, or where.
$ChangingParts = 'build|env|host|include|patch|paths|profile|target|unstable'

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

# Every build goes into the one folder that this run made, whatever a setting says.
function Invoke-Build([string[]] $Words) {
    Invoke-Cargo (@('build', '--release', '--locked', '--target-dir', $Building, '--target', $BuildFor) + $Words)
}

# Cargo also reads settings files outside the repository: in each folder above it, and in its
# own folder. What such a file sets cannot be taken back here.
function Assert-NoOutsideSettings {
    $folders = @()
    $above = Split-Path -Parent $Root
    while ($above) {
        $folders += Join-Path $above '.cargo'
        $above = Split-Path -Parent $above
    }
    if ($env:CARGO_HOME) {
        $folders += $env:CARGO_HOME
    } else {
        $folders += Join-Path $env:USERPROFILE '.cargo'
    }
    foreach ($folder in $folders) {
        foreach ($name in @('config', 'config.toml')) {
            $file = Join-Path $folder $name
            if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
                continue
            }
            foreach ($line in [System.IO.File]::ReadAllLines($file)) {
                if ($line -match "^\s*\[*\s*[`"']?($ChangingParts)[`"']?\s*[\].=]") {
                    throw "The settings file $file has a part `"$($Matches[1])`", which can change what is built. Take that part out for this build."
                }
            }
        }
    }
}

# What the finished setup program says it carries, line by line.
function Get-CarriedLines([string] $Setup) {
    $start = New-Object System.Diagnostics.ProcessStartInfo $Setup, 'payload'
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $process = [System.Diagnostics.Process]::Start($start)
    try {
        $said = $process.StandardOutput.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) {
            throw "The setup program ended with status $($process.ExitCode) when it was asked what it carries."
        }
    } finally {
        $process.Dispose()
    }
    return $said.Trim() -split "`r?`n"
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
foreach ($name in @([System.Environment]::GetEnvironmentVariables().Keys)) {
    if ($name -match $Changing -and $name -ne 'CARGO_BUILD_JOBS') {
        $before[$name] = [System.Environment]::GetEnvironmentVariable($name)
        [System.Environment]::SetEnvironmentVariable($name, $null)
    }
}
Push-Location -LiteralPath $Root
try {
    # 1. What is built is what a commit holds.
    $commit = Invoke-Git @('rev-parse', 'HEAD')
    $dirty = [bool] (Invoke-Git @('status', '--porcelain'))
    if ($dirty -and -not $AllowDirty) {
        throw 'The work folder has changes that no commit holds. Commit them, or use -AllowDirty.'
    }

    Assert-NoOutsideSettings

    # 2. The three checks.
    if (-not $SkipChecks) {
        Invoke-Cargo @('fmt', '--all', '--', '--check')
        Invoke-Cargo @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
        Invoke-Cargo @('test', '--workspace', '--locked')
    }

    # 3. The three programs that setup carries. The folder is new and empty, so what lies in it
    # afterwards was built by this run.
    $Building = New-EmptyFolder 'release-build'
    $built = Join-Path $Building "$BuildFor\release"
    Invoke-Build @('--package', 'ccomem-reader', '--bin', 'ccomem-reader')
    Invoke-Build @('--package', 'ccomem-app', '--bin', 'ccomem', '--bin', 'ccomemw')

    # 4. Those three, and nothing else, in a folder of their own.
    $payload = New-EmptyFolder 'release-carried'
    foreach ($name in $Carried) {
        Copy-Item -LiteralPath (Join-Path $built $name) -Destination $payload
    }

    # 5. The setup program. Its build script takes the three files from the folder named here.
    [System.Environment]::SetEnvironmentVariable('CCOMEM_PAYLOAD', $payload)
    Invoke-Build @('--package', 'ccomem-setup', '--bin', 'ccomem-setup')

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

    # 7. The finished file is asked what it carries. That must be what this run built.
    $expected = foreach ($name in $Carried) {
        $file = Join-Path $built $name
        "${name}: $((Get-Item -LiteralPath $file).Length) bytes, SHA-256 $(Get-Sha256 $file)"
    }
    $carries = Get-CarriedLines (Join-Path $out $setup)
    if (($carries -join "`n") -cne ($expected -join "`n")) {
        throw 'The setup program does not carry the programs that were just built.'
    }

    # 8. What was made, and of what.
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
    [System.Environment]::SetEnvironmentVariable('CCOMEM_PAYLOAD', $null)
    foreach ($name in $before.Keys) {
        [System.Environment]::SetEnvironmentVariable($name, $before[$name])
    }
}
exit $status
