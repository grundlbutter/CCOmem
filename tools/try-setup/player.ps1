# What an ordinary Windows account does while setup is tried. try-setup.ps1, beside this file,
# starts it under that account. It prints one line for each thing it did.

param(
    # agree: keeps a yes to the notice, as setup does after its window.
    # ask:   asks a pipe of the reader, as docs/LOCAL-API.md says.
    # reach: tries what an ordinary account must not be able to do.
    # kept:  shows what an install keeps for the person: their settings and their sign-in entry.
    [Parameter(Mandatory = $true)] [ValidateSet('agree', 'ask', 'reach', 'kept')] [string] $Do,
    [string] $Pipe = 'ccomem-data',
    # The requests, with a semicolon between two.
    [string] $Requests = 'info',
    # Asks again until the last answer holds this, or the time is up.
    [string] $Until = '',
    [int] $Seconds = 20
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Read-Exactly($From, [int] $Count) {
    $bytes = New-Object byte[] $Count
    $at = 0
    while ($at -lt $Count) {
        $got = $From.Read($bytes, $at, $Count - $at)
        if ($got -eq 0) {
            throw 'the reader hung up'
        }
        $at += $got
    }
    return , $bytes
}

# One question and its answer: the JSON text, or the bytes as hexadecimal.
function Get-Answer($Client, [string] $Request) {
    $words = [System.Text.Encoding]::ASCII.GetBytes($Request)
    $Client.Write([System.BitConverter]::GetBytes([uint32] $words.Length), 0, 4)
    $Client.Write($words, 0, $words.Length)
    $Client.Flush()
    $answer = Read-Exactly $Client ([System.BitConverter]::ToUInt32((Read-Exactly $Client 4), 0))
    $rest = New-Object byte[] ($answer.Length - 1)
    [System.Array]::Copy($answer, 1, $rest, 0, $rest.Length)
    if ($answer[0] -eq [byte][char] 'J') {
        return [System.Text.Encoding]::UTF8.GetString($rest)
    }
    return 'bytes ' + [System.BitConverter]::ToString($rest).Replace('-', '').ToLowerInvariant()
}

# Opens the pipe with the rights and the level that the document names. Gives nothing when there is
# none of that name.
function Open-Pipe {
    $rights = [IO.Pipes.PipeAccessRights] 'ReadData, WriteData, ReadAttributes, ReadPermissions, Synchronize'
    $client = New-Object IO.Pipes.NamedPipeClientStream '.', $Pipe, $rights, 'None', 'Identification', 'None'
    try {
        $client.Connect(5000)
    } catch {
        $client.Dispose()
        if ($_.Exception.GetBaseException() -is [TimeoutException]) {
            return
        }
        throw
    }
    return $client
}

# Does something that must be refused, and says which of the two it was, and why.
function Test-Refused([string] $What, [scriptblock] $Attempt) {
    try {
        & $Attempt | Out-Null
        Write-Output "DONE: $What"
    } catch {
        $why = ($_.Exception.GetBaseException().Message -split "`r?`n")[0]
        Write-Output "refused: $What ($why)"
    }
}

function Invoke-ServiceControl([string[]] $Words) {
    & "$env:SystemRoot\System32\sc.exe" @Words | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "sc ended with $LASTEXITCODE"
    }
}

switch ($Do) {
    'agree' {
        $folder = Join-Path $env:LOCALAPPDATA 'CCOmem'
        New-Item -ItemType Directory -Path $folder -Force | Out-Null
        $now = [int64] ([DateTime]::UtcNow - [DateTime] '1970-01-01').TotalSeconds
        $kept = '{"consent":{"agreed":true,"at":' + $now +
            ',"share":false,"site":"cco.ccoverwatch.com","version":1},"start":"windows"}'
        [System.IO.File]::WriteAllText((Join-Path $folder 'settings.json'), $kept)
        Write-Output 'kept'
    }
    'ask' {
        $client = Open-Pipe
        if (-not $client) {
            Write-Output 'no such pipe'
            exit 1
        }
        try {
            $clock = [System.Diagnostics.Stopwatch]::StartNew()
            do {
                $answers = @($Requests -split ';' | ForEach-Object { "$_ -> " + (Get-Answer $client $_) })
                $enough = -not $Until -or $answers[-1].Contains($Until)
                if (-not $enough) {
                    Start-Sleep -Milliseconds 500
                }
            } until ($enough -or $clock.Elapsed.TotalSeconds -ge $Seconds)
            Write-Output $answers
            Write-Output "after $([math]::Round($clock.Elapsed.TotalSeconds, 1)) s"
        } finally {
            $client.Dispose()
        }
    }
    'reach' {
        $programs = Join-Path $env:ProgramFiles 'CCOmem'
        # Of the three programs one that does not run now, for the file of one that runs is refused
        # to everybody.
        $app = Join-Path $programs 'ccomem.exe'
        $inStart = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\CCOmem.lnk'
        Test-Refused 'stop the service' { Invoke-ServiceControl @('stop', 'CCOmemReader') }
        Test-Refused 'disable the service' { Invoke-ServiceControl @('config', 'CCOmemReader', 'start=', 'disabled') }
        Test-Refused 'remove the service' { Invoke-ServiceControl @('delete', 'CCOmemReader') }
        Test-Refused 'put a file beside the programs' { [System.IO.File]::WriteAllText((Join-Path $programs 'new.txt'), 'x') }
        Test-Refused 'change a program' { [System.IO.File]::OpenWrite($app).Dispose() }
        Test-Refused 'rename a program' { [System.IO.File]::Move($app, "$app.moved") }
        Test-Refused 'change the entry in the Start menu' { [System.IO.File]::OpenWrite($inStart).Dispose() }
        Test-Refused 'look into the data folder' { [System.IO.Directory]::GetFileSystemEntries((Join-Path $env:ProgramData 'CCOmem')) }
        Test-Refused 'let other programs read the game' { New-Item -Path 'HKLM:\SOFTWARE\CCOmem' -Force | New-ItemProperty -Name 'RawApi' -Value 1 }
        Test-Refused 'make a pipe of the same name' { (New-Object IO.Pipes.NamedPipeServerStream 'ccomem-data', 'InOut', 32).Dispose() }
    }
    'kept' {
        $settings = Join-Path $env:LOCALAPPDATA 'CCOmem\settings.json'
        $kept = if (Test-Path $settings) { [System.IO.File]::ReadAllText($settings) } else { 'none' }
        Write-Output "settings: $($kept -replace '\s+', '')"
        $entry = (Get-Item 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run').GetValue('CCOmem', 'none')
        Write-Output "at sign-in: $entry"
    }
}
