# Tries the finished setup program for real, in Windows PowerShell 5.1:
#
#     powershell -NoProfile -ExecutionPolicy Bypass -File tools\try-setup\try-setup.ps1 `
#         -Setup <the setup program> -StandIn <the folder that cargo built the stand-in into>
#
# It installs CCOmem with administrator rights, lets the installed reader read a stand-in game that
# runs under an ordinary Windows account, lets other programs read that game and stops that again,
# installs again in the other ways, and removes everything. Then it does the same as a person does,
# through the windows of setup, and goes through the window of CCOmem itself: its pages, its X, the
# entry in the Start menu, and the ways to end it. What it saw goes into the notes of the run, which
# everybody can read.
#
# It makes three Windows accounts and does not remove them, so it is only for a machine that is thrown
# away afterwards, and it refuses to start on any but one of GitHub's. What it cannot try: Windows'
# question for permission, which these machines do not ask, the icon beside the clock, a link to a
# site, and the real game.

param(
    [Parameter(Mandatory = $true)] [string] $Setup,
    [Parameter(Mandatory = $true)] [string] $StandIn
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    Write-Host 'This is only for a machine of GitHub that is thrown away afterwards. Nothing was done.'
    exit 1
}

$Programs = Join-Path $env:ProgramFiles 'CCOmem'
$Data = Join-Path $env:ProgramData 'CCOmem'
$Names = @('ccomem-reader.exe', 'ccomem.exe', 'ccomemw.exe', 'ccomem-setup.exe')
$Installed = Join-Path $Programs 'ccomem-setup.exe'
$Service = 'CCOmemReader'
$Entry = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\CCOmem'
$Switch = 'HKLM:\SOFTWARE\CCOmem'
$StartEntry = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\CCOmem.lnk'
$PowerShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'

# A folder that the ordinary accounts can read, for what they start.
$Place = Join-Path $env:SystemDrive '\ccomem-trial'

# What was seen since the last note of the run, what was wrong in any part, and how much was looked at.
$Lines = New-Object System.Collections.Generic.List[string]
$Bad = New-Object System.Collections.Generic.List[string]
$Looked = 0

function Write-Line([string] $Line) {
    Write-Host $Line
    $Lines.Add($Line)
}

# A note of the run. GitHub takes one line, cuts it after 4,096 characters, and takes ten of each kind.
function Write-Note([string] $Kind, [string] $Title, [string[]] $Text) {
    $joined = $Text -join "`n"
    $joined = $joined.Substring(0, [Math]::Min($joined.Length, 4000))
    $joined = $joined.Replace('%', '%25').Replace("`r", '').Replace("`n", '%0A')
    Write-Host "::$Kind title=${Title}::$joined"
}

# Holds something against what was seen. The trial goes on either way.
function Test-That([string] $What, [bool] $Holds, [string] $Seen = '') {
    $script:Looked += 1
    $line = if ($Holds) { "good: $What" } else { "NOT SO: $What" }
    $seen = $Seen.Trim()
    $most = if ($Holds) { 200 } else { 1500 }
    if ($seen.Length -gt $most) {
        $seen = $seen.Substring(0, $most) + ' ...'
    }
    if ($seen) {
        $line += " [$seen]"
    }
    Write-Line $line
    if (-not $Holds) {
        $Bad.Add($line)
    }
}

# Puts what was seen into a note, when it fills one or when there is no more to come.
function Write-Seen([switch] $All) {
    while ($Lines.Count -gt 0) {
        $count = 0
        $length = 0
        while ($count -lt $Lines.Count -and $length + $Lines[$count].Length -lt 3900) {
            $length += $Lines[$count].Length + 1
            $count += 1
        }
        if ($count -eq $Lines.Count -and -not $All) {
            return
        }
        $count = [Math]::Max($count, 1)
        Write-Note 'notice' 'The trial of setup' $Lines.GetRange(0, $count)
        $Lines.RemoveRange(0, $count)
    }
}

function Invoke-Part([string] $Name, [scriptblock] $Do) {
    Write-Line "== $Name"
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        & $Do
    } catch {
        Test-That "$Name goes through" $false "$($_.Exception.Message) Line $($_.InvocationInfo.ScriptLineNumber)."
    }
    Write-Line "it took $([math]::Round($clock.Elapsed.TotalSeconds, 1)) s"
    Write-Seen
}

# A word of a command line, as Windows takes it apart again.
function Format-Word([string] $Word) {
    if ($Word -notmatch '[\s;"]') {
        return $Word
    }
    return '"' + (($Word -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
}

# Starts a program without a window. With a player it runs under that account.
function Start-Program([string] $File, [string[]] $Words, $Player = $null) {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $File
    $start.Arguments = ($Words | ForEach-Object { Format-Word $_ }) -join ' '
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.WorkingDirectory = $Place
    if ($Player) {
        $start.UserName = $Player.Name
        $start.Domain = '.'
        $start.Password = $Player.Password
        $start.LoadUserProfile = $true
    }
    return [System.Diagnostics.Process]::Start($start)
}

# Runs one to its end, and gives what it said and the number it ended with.
function Invoke-Program([string] $File, [string[]] $Words, $Player = $null, [int] $Seconds = 90) {
    $process = Start-Program $File $Words $Player
    $process.StandardInput.Close()
    $said = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    $status = 'still running'
    if ($process.WaitForExit($Seconds * 1000)) {
        $status = $process.ExitCode
    } else {
        $process.Kill()
    }
    return [pscustomobject] @{ Status = $status; Said = ($said.Result + $errors.Result).Trim() }
}

# The steps of setup that need administrator rights, as setup starts itself for them.
function Invoke-Setup([string] $File, [string[]] $Words, [int] $Expected = 0) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $ended = Invoke-Program $File (@('elevated') + $Words)
    $from = if ($File -eq $Installed) { 'the installed setup' } else { 'setup' }
    Test-That "$from, $($Words -join ' '), ends with $Expected" ($ended.Status -eq $Expected) `
        "$($ended.Status) $($ended.Said) after $([math]::Round($clock.Elapsed.TotalSeconds, 1)) s"
}

function Invoke-Player($Player, [string[]] $Words) {
    $file = Join-Path $Place 'player.ps1'
    return Invoke-Program $PowerShell (@('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $file) + $Words) $Player
}

# The windows that a program has on the screen.
function Get-Windows($Of) {
    foreach ($window in [Trial.Window]::Shown($Of.Id)) {
        try {
            [System.Windows.Automation.AutomationElement]::FromHandle($window)
        } catch {
            # It closed a moment ago.
            continue
        }
    }
}

# What each of them says, if it says anything.
function Get-Said($Of) {
    foreach ($window in [Trial.Window]::Shown($Of.Id)) {
        [Trial.Window]::Words($window) | Where-Object { $_ }
    }
}

# Looks for a button in the windows of a program. Gives it, and all that its window says, or nothing
# when no window has one of that name.
function Find-Button($Of, [string] $Button) {
    $every = [System.Windows.Automation.Condition]::TrueCondition
    foreach ($window in (Get-Windows $Of)) {
        foreach ($part in $window.FindAll('Descendants', $every)) {
            # Each button is a window of its own, inside the other.
            if ($part.Current.Name -eq $Button -and $part.Current.NativeWindowHandle) {
                return [pscustomobject] @{
                    Target = [IntPtr] $part.Current.NativeWindowHandle
                    Said = [Trial.Window]::Words($window.Current.NativeWindowHandle)
                }
            }
        }
    }
}

# Waits until a program shows a window with this button, and presses it until it is gone. Gives all
# that the window says, or nothing when no such window came.
function Push-Button($Of, [string] $Button, [int] $Seconds = 60) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not $Of.HasExited -and $clock.Elapsed.TotalSeconds -lt $Seconds) {
        $found = Find-Button $Of $Button
        if ($found) {
            do {
                # The message that clicks a button: BM_CLICK. One that comes while the window is
                # still on its way up is lost.
                [void] [Trial.Window]::PostMessage($found.Target, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)
                $until = $clock.Elapsed.TotalSeconds + 1
                while ([Trial.Window]::IsWindow($found.Target) -and $clock.Elapsed.TotalSeconds -lt $until) {
                    Start-Sleep -Milliseconds 50
                }
            } while ([Trial.Window]::IsWindow($found.Target) -and $clock.Elapsed.TotalSeconds -lt $Seconds)
            return $found.Said
        }
        Start-Sleep -Milliseconds 200
    }
    return ''
}

# Waits until a window of a program says this, and gives all that it says, or nothing when none did.
function Wait-Said($Of, [string] $Text, [int] $Seconds = 60) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not $Of.HasExited -and $clock.Elapsed.TotalSeconds -lt $Seconds) {
        foreach ($said in (Get-Said $Of)) {
            if ($said -match $Text) {
                return $said
            }
        }
        Start-Sleep -Milliseconds 100
    }
    return ''
}

# Waits for a button, presses it once, and waits until a window says this. It is for a window that
# stays when its button was pressed: Push-Button would press again and again. Gives all that the
# window says in the end, or nothing.
function Push-Once($Of, [string] $Button, [string] $Until, [int] $Seconds = 60) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not (Find-Button $Of $Button)) {
        if ($Of.HasExited -or $clock.Elapsed.TotalSeconds -ge $Seconds) {
            return ''
        }
        Start-Sleep -Milliseconds 200
    }
    # The window is up after that, and the button may be another one than a moment ago.
    Start-Sleep -Seconds 1
    $found = Find-Button $Of $Button
    if (-not $found) {
        return ''
    }
    [void] [Trial.Window]::PostMessage($found.Target, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)
    return Wait-Said $Of $Until $Seconds
}

# Waits until setup is open, and gives its process.
function Wait-Setup {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 20) {
        $found = @(Get-Process -Name 'ccomem-setup' -ErrorAction SilentlyContinue)
        if ($found.Count -eq 1) {
            # Windows keeps the number that a program ended with only for somebody who has it open.
            [void] $found[0].Handle
            return $found[0]
        }
        Start-Sleep -Milliseconds 100
    }
    throw "setup did not open: $($found.Count)"
}

# Lets the person's own app open setup, and gives setup's process. The app does not wait for setup,
# which replaces or removes the app's file.
function Open-Setup([string] $Word) {
    $app = Invoke-Program (Join-Path $Programs 'ccomem.exe') @($Word) $person
    Test-That "ccomem $Word opens setup and ends" `
        ($app.Status -eq 0 -and $app.Said -eq 'Setup opens in a window of its own.') "$($app.Status) $($app.Said)"
    return Wait-Setup
}

# Waits for the end of a program whose last button was pressed.
function Test-Ended($Of, [int] $Expected) {
    $status = if ($Of.WaitForExit(30000)) { $Of.ExitCode } else { 'still running' }
    Test-That "setup ends with $Expected" ($status -eq $Expected) "$status"
}

# Waits until the programs of CCOmem without a console are these, by the word that each was started
# with, and no other one.
function Test-Background([string] $What, [string[]] $Words) {
    $expected = @($Words | ForEach-Object { "`"$Programs\ccomemw.exe`" $_" })
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Seconds 1
        $now = @(Get-CimInstance Win32_Process -Filter "Name='ccomemw.exe'" | ForEach-Object { $_.CommandLine })
        $as = ($now -join '; ') -ceq ($expected -join '; ')
    } until ($as -or $clock.Elapsed.TotalSeconds -ge 20)
    Test-That $What $as "$($now.Count): $($now -join '; ')"
}

# Ends the app without a console with "ccomem stop". It has 10 seconds for that, whatever stands open.
function Test-Stop($Of, $Player, [string] $When) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $stop = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('stop') $Player
    $ended = $Of.WaitForExit(15000)
    $seconds = [math]::Round($clock.Elapsed.TotalSeconds, 1)
    Test-That "ccomem stop ends it within 10 seconds $When" ($stop.Status -eq 0 -and $ended -and $seconds -lt 10) `
        "$($stop.Status) $($stop.Said) $seconds s"
    if (-not $ended) {
        $Of.Kill()
    }
}

# The app without a console stays, also while there is nobody to send to, and ends when it is asked.
function Test-Stays($Player, [string] $When) {
    $quiet = Start-Program (Join-Path $Programs 'ccomemw.exe') @('run') $Player
    $ended = $quiet.WaitForExit(8000)
    Test-That "$When the app in the background stays" (-not $ended) $(if ($ended) { "it ended with $($quiet.ExitCode)" })
    Test-Stop $quiet $Player $When
}

# Waits until the window of CCOmem is on the screen. Gives its program, the window, and its two parts:
# the list on the left and the page on the right.
function Wait-App([int] $Seconds = 30) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        foreach ($program in @(Get-Process -Name 'ccomemw' -ErrorAction SilentlyContinue)) {
            foreach ($shown in (Get-Windows $program)) {
                if ($shown.Current.ClassName -eq 'CCOmem.Window') {
                    [void] $program.Handle
                    $window = [IntPtr] $shown.Current.NativeWindowHandle
                    return [pscustomobject] @{
                        Program = $program
                        Title = $shown.Current.Name
                        Window = $window
                        List = [Trial.Window]::Part($window, 'SysListView32')
                        Page = [Trial.Window]::Part($window, 'CCOmem.Sheet')
                    }
                }
            }
        }
        Start-Sleep -Milliseconds 200
    }
    throw 'no window of CCOmem came'
}

# Opens CCOmem as a click on its entry in the Start menu does, and gives its window.
function Open-App($Player) {
    # Windows' command shell opens it with "start", which takes the first words between quotation
    # marks as the title of a window.
    $shell = Join-Path $env:SystemRoot 'System32\cmd.exe'
    $opened = Invoke-Program $shell @('/d', '/c', 'start', 'the entry', $StartEntry) $Player
    if ($opened.Status -ne 0) {
        throw "the entry in the Start menu does not open: $($opened.Status) $($opened.Said)"
    }
    return Wait-App
}

# Goes to a page by the keyboard: the key Home to the first one, and an arrow down for each further one.
function Open-Page($App, [int] $Further) {
    foreach ($key in @(0x24) + @(0x28) * $Further) {
        # The messages of a key that goes down and up again: WM_KEYDOWN and WM_KEYUP.
        [void] [Trial.Window]::PostMessage($App.List, 0x100, [IntPtr] $key, [IntPtr] 1)
        [void] [Trial.Window]::PostMessage($App.List, 0x101, [IntPtr] $key, [IntPtr] 1)
    }
}

# Waits until the page says this, and holds it against what stands there.
function Test-Page($App, [string] $What, [string] $Text, [int] $Seconds = 20) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 100
        $said = [Trial.Window]::Words($App.Page)
    } until ($said -match $Text -or $App.Program.HasExited -or $clock.Elapsed.TotalSeconds -ge $Seconds)
    Test-That $What ($said -match $Text) $said
}

# Closes the window by its X, which must not end the program.
function Close-App($App) {
    # The message that a click on the X gives a window: WM_SYSCOMMAND with SC_CLOSE.
    [void] [Trial.Window]::PostMessage($App.Window, 0x112, [IntPtr] 0xF060, [IntPtr]::Zero)
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ([Trial.Window]::IsWindowVisible($App.Window) -and $clock.Elapsed.TotalSeconds -lt 10) {
        Start-Sleep -Milliseconds 100
    }
    Test-That 'the X closes the window, and the program goes on' `
        (-not [Trial.Window]::IsWindowVisible($App.Window) -and -not $App.Program.HasExited)
}

# An account in the group Users, or for an administrator in theirs. The groups go by their numbers:
# their names are others in other languages.
function New-Player([string] $Name, [string] $Group = 'S-1-5-32-545') {
    $password = ConvertTo-SecureString "$([guid]::NewGuid())-Aa1" -AsPlainText -Force
    New-LocalUser -Name $Name -Password $password | Out-Null
    Add-LocalGroupMember -SID $Group -Member $Name
    return [pscustomobject] @{ Name = $Name; Password = $password }
}

function Get-Reader {
    return Get-CimInstance Win32_Service -Filter "Name='$Service'"
}

# Waits until the service has ended, and gives the seconds that it took.
function Wait-Ended([int] $Seconds) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ((Get-Reader).State -ne 'Stopped' -and $clock.Elapsed.TotalSeconds -lt $Seconds) {
        Start-Sleep -Milliseconds 500
    }
    return [math]::Round($clock.Elapsed.TotalSeconds, 1)
}

# Whether something of CCOmem is on the machine: the reader's service, or one of these.
function Test-Anything([string[]] $Of = @($Programs, $Data, $Entry, $Switch, $StartEntry)) {
    return [bool] ((Get-Reader) -or ($Of | Where-Object { Test-Path -LiteralPath $_ }))
}

function Get-Sum([string] $File) {
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $File).Hash.ToLowerInvariant()
}

function Get-AtRestart {
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager'
    $waiting = (Get-ItemProperty -LiteralPath $key).PSObject.Properties['PendingFileRenameOperations']
    return @(if ($waiting) { $waiting.Value | Where-Object { $_ -match 'CCOmem' } })
}

# The machine's search path as it is written, with its kind and with no name in it replaced.
function Get-SearchPath {
    $key = Get-Item -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
    return "$($key.GetValueKind('Path')) $($key.GetValue('Path', '', 'DoNotExpandEnvironmentNames'))"
}

function Test-SearchPath([bool] $Added = $true) {
    $now = Get-SearchPath
    if (-not $Added) {
        Test-That 'the search path is what it was before' ($now -ceq $PathBefore) $(if ($now -cne $PathBefore) { $now })
        return
    }
    $longer = if ($PathBefore.EndsWith(';')) { "$PathBefore$Programs;" } else { "$PathBefore;$Programs" }
    Test-That 'the folder stands once in the search path, and the rest is as before' ($now -ceq $longer) `
        $(if ($now -cne $longer) { $now })
}

# The entry in the Start menu, as Windows reads it. Nothing is started from it. The folder is looked
# through with all that is in it, so that a second one would be found.
function Test-StartMenu([bool] $There = $true) {
    $folder = Split-Path $StartEntry
    $all = @(Get-ChildItem -LiteralPath $folder -Recurse -Force | Where-Object { $_.Name -match 'CCOmem' } |
            ForEach-Object { $_.FullName })
    if (-not $There) {
        Test-That 'the Start menu has nothing of CCOmem' ($all.Count -eq 0) ($all -join ' ')
        return
    }
    Test-That 'the Start menu has one entry for CCOmem' `
        ($all.Count -eq 1 -and $all[0] -eq $StartEntry) ($all -join ' ')
    $read = (New-Object -ComObject WScript.Shell).CreateShortcut($StartEntry)
    Test-That 'it leads to the installed app, with the word show and nothing else' `
        ($read.TargetPath -eq "$Programs\ccomemw.exe" -and $read.Arguments -ceq 'show' -and -not $read.WorkingDirectory) `
        "$($read.TargetPath) $($read.Arguments) $($read.WorkingDirectory)"
}

# The service as setup registers it: its start type, its command and its account.
function Test-Registered([string] $StartMode, [string] $State, [string] $Words) {
    $reader = Get-Reader
    Test-That "the service is there, $StartMode, $State" `
        ($reader.StartMode -eq $StartMode -and $reader.State -eq $State) "$($reader.StartMode) $($reader.State)"
    $command = "`"$Programs\ccomem-reader.exe`" $Words"
    Test-That "its command is the installed reader, $Words" ($reader.PathName -ceq $command) $reader.PathName
    Test-That 'it runs as the system' ($reader.StartName -eq 'LocalSystem') $reader.StartName
}

function Test-Files {
    $list = @(Get-ChildItem -LiteralPath $Programs -Force | ForEach-Object { $_.Name } | Sort-Object)
    Test-That 'four programs are in the folder and nothing else' `
        (($list -join ' ') -eq (($Names | Sort-Object) -join ' ')) ($list -join ' ')
    foreach ($name in $Names) {
        $expected = if ($name -eq 'ccomem-setup.exe') { Get-Sum $Setup } else { $Sums[$name] }
        Test-That "$name is the one that setup carries" ((Get-Sum (Join-Path $Programs $name)) -eq $expected)
    }
}

# The parts run one after the other, and each needs the ones before it.

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Trial -Name Window -ReferencedAssemblies Accessibility `
    -UsingNamespace Accessibility, System.Collections.Generic -MemberDefinition @'
[DllImport("user32.dll")]
public static extern bool PostMessage(IntPtr window, uint message, IntPtr first, IntPtr second);
[DllImport("user32.dll")]
public static extern bool IsWindow(IntPtr window);
[DllImport("user32.dll")]
public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
static extern IntPtr FindWindowEx(IntPtr of, IntPtr after, string kind, string title);
delegate bool Each(IntPtr window, IntPtr more);
[DllImport("user32.dll")]
static extern bool EnumWindows(Each each, IntPtr more);
[DllImport("user32.dll")]
static extern uint GetWindowThreadProcessId(IntPtr window, out uint program);
[DllImport("oleacc.dll")]
static extern int AccessibleObjectFromWindow(IntPtr window, uint part, ref Guid kind,
    [MarshalAs(UnmanagedType.Interface)] out IAccessible found);
[DllImport("oleacc.dll")]
static extern int AccessibleChildren(IAccessible of, int first, int count,
    [Out, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 2)] object[] children, out int got);

// The windows that a program has on the screen, also one that belongs to another one of them, as the
// notice does to the window of CCOmem.
public static IntPtr[] Shown(int program) {
    var found = new List<IntPtr>();
    EnumWindows((window, more) => {
        uint whose;
        GetWindowThreadProcessId(window, out whose);
        if (whose == program && IsWindowVisible(window)) {
            found.Add(window);
        }
        return true;
    }, IntPtr.Zero);
    return found.ToArray();
}

// The first part of a window that is of this kind.
public static IntPtr Part(IntPtr of, string kind) {
    return FindWindowEx(of, IntPtr.Zero, kind, null);
}

// What a window says, as a screen reader gets it: its texts, the rows of its lists, and the words on
// its buttons and beside its boxes and circles. This is the older of Windows' two ways to ask for
// them. By the newer one, which finds the buttons above, only the first window of a program has any.
public static string Words(IntPtr window) {
    var words = new List<string>();
    var kind = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
    IAccessible top;
    if (AccessibleObjectFromWindow(window, 0xFFFFFFFC, ref kind, out top) == 0) {
        Collect(top, 0, words, 0);
    }
    return string.Join(" | ", words);
}

static void Collect(IAccessible of, object self, List<string> words, int depth) {
    try {
        // 1 to 3 are the title bar, the menu and a scroll bar, which are Windows' own. 34 is a row of
        // a list, 41 is a text, and 43 to 45 are a button, a box and a circle.
        int what = (int) of.get_accRole(self);
        if (what <= 3) {
            return;
        }
        string name = of.get_accName(self);
        if ((what == 34 || what == 41 || what >= 43 && what <= 45) && !string.IsNullOrEmpty(name)) {
            words.Add(name);
        }
    } catch (Exception) {
        // A part that says nothing of itself.
    }
    if (!(self is int) || (int) self != 0 || depth > 8 || of.accChildCount <= 0) {
        return;
    }
    var children = new object[of.accChildCount];
    int got;
    AccessibleChildren(of, 0, children.Length, children, out got);
    for (int at = 0; at < got; at++) {
        var child = children[at] as IAccessible;
        Collect(child ?? of, child == null ? children[at] : 0, words, depth + 1);
    }
}
'@

$Setup = (Resolve-Path -LiteralPath $Setup).Path
$PathBefore = Get-SearchPath
$Sums = @{}
$Began = Get-Date
$game = $null

Invoke-Part 'The machine' {
    $windows = Get-CimInstance Win32_OperatingSystem
    Write-Line "$($windows.Caption) $($windows.Version), $((Get-Culture).Name)"
    $policy = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
    Write-Line "EnableLUA $($policy.EnableLUA), ConsentPromptBehaviorAdmin $($policy.ConsentPromptBehaviorAdmin)"
    $own = [System.Diagnostics.Process]::GetCurrentProcess()
    Write-Line "session $($own.SessionId), a desktop: $([Environment]::UserInteractive)"
    Test-That 'nothing of CCOmem is there' (-not (Test-Anything))

    New-Item -ItemType Directory -Path $Place | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'player.ps1') -Destination $Place
    foreach ($name in @('examples\standin.exe', 'reader-fakegame.exe')) {
        Copy-Item -LiteralPath (Join-Path $StandIn $name) -Destination $Place
    }
    $plan = Invoke-Program $Setup @('plan', 'start=windows')
    Test-That 'setup prints its plan, with the entry in the Start menu' `
        ($plan.Status -eq 0 -and $plan.Said.Contains("$StartEntry. ")) $plan.Status
    foreach ($line in (Invoke-Program $Setup @('payload')).Said -split "`r?`n") {
        if ($line -match '^(\S+): \d+ bytes, SHA-256 ([0-9a-f]{64})$') {
            $Sums[$Matches[1]] = $Matches[2]
        }
    }
    Test-That 'setup carries three programs' ($Sums.Count -eq 3) $Sums.Count
    $script:one = New-Player 'trial-one'
    $script:two = New-Player 'trial-two'
    $script:person = New-Player 'trial-person' 'S-1-5-32-544'
}

Invoke-Part 'The install, starting with Windows' {
    Invoke-Setup $Setup @('install', 'service=auto')
    Test-Files
    Test-Registered 'Auto' 'Running' 'service'
    $rights = (& "$env:SystemRoot\System32\sc.exe" sdshow $Service) -join ''
    Test-That 'people may start the service and ask about it, no more' ($rights -match '\(A;;CCLCSWRPLOCRRC;;;IU\)') $rights
    $folder = (Get-Acl -LiteralPath $Programs).Sddl
    Test-That 'only administrators change the programs' `
        ($folder -match '^O:BA.*D:P[A-Z]*\(A;OICI;FA;;;SY\)\(A;OICI;FA;;;BA\)\(A;OICI;0x1200a9;;;BU\)$') $folder
    foreach ($name in @($Data, (Join-Path $Data 'reader'))) {
        $folder = (Get-Acl -LiteralPath $name).Sddl
        Test-That "only administrators look into $name" `
            ($folder -match '^O:BA.*D:P[A-Z]*\(A;OICI;FA;;;SY\)\(A;OICI;FA;;;BA\)$') $folder
    }
    $shown = Get-ItemProperty -LiteralPath $Entry
    Test-That 'Windows lists it as installed' ($shown.DisplayName -eq 'CCOmem (CCO Memory Service)') `
        "$($shown.DisplayName) $($shown.DisplayVersion), $($shown.EstimatedSize) KiB, $($shown.UninstallString)"
    Test-SearchPath
    Test-StartMenu
    $found = Invoke-Program "$env:SystemRoot\System32\where.exe" @('ccomem') $one
    Test-That 'a new program finds ccomem by its name' ($found.Said -eq "$Programs\ccomem.exe") $found.Said
    $byHand = Invoke-Program (Join-Path $Programs 'ccomem-reader.exe') @('service')
    Test-That 'the reader refuses to be a service by hand' ($byHand.Status -eq 2) "$($byHand.Status) $($byHand.Said)"
}

Invoke-Part 'An ordinary account plays' {
    $script:game = Start-Program (Join-Path $Place 'standin.exe') @('--known-build') $one
    $said = $game.StandardOutput.ReadLine()
    Test-That 'the stand-in game runs' ($said -match '^stand-in: (\d+)$') $said
    $script:client = $Matches[1]
    # The stand-in lists its warehouse every 30 seconds, and the reader hears only what comes from now on.
    $asked = Invoke-Player $one @('-Do', 'ask', '-Requests', 'info;clients;book', '-Until', '"warehouse:', '-Seconds', '45')
    Test-That 'the reader knows the character, its bag and its warehouse' `
        ($asked.Said -match '"name":"Alpha"' -and $asked.Said -match '"uid":7100001' -and `
            $asked.Said -match '"uid":7300003') $asked.Said
    $known = "`"pid`": $client, `"build`": `"1108`", `"known`": true, `"image`": [1797831789, 42778624], "
    Test-That 'of a build that it knows' $asked.Said.Contains($known)

    $asked = Invoke-Player $two @('-Do', 'ask', '-Requests', 'clients;book', '-Until', 'Alpha', '-Seconds', '5')
    Test-That 'another account gets nothing of it' `
        ($asked.Said -match '"clients": \[\]' -and $asked.Said -match '"characters": \[\]' -and `
            $asked.Said -notmatch 'Alpha|7100') $asked.Said

    $tried = Invoke-Player $one @('-Do', 'reach')
    $refused = @($tried.Said -split "`r?`n" | Where-Object { $_ -match '^refused: .+ \(.*(denied|not allowed|ended with 5).*\)$' })
    Test-That 'an ordinary account can change nothing: ten attempts, all without the right' `
        ($tried.Status -eq 0 -and $tried.Said -notmatch 'DONE' -and $refused.Count -eq 10) $tried.Said

    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('status') $one
    Test-That 'the app asks nobody before a yes to the notice' ($shown.Said -match 'Reader: it is not asked before') $shown.Said
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('preview') $one
    Test-That 'the app shows nothing before a yes to the notice' `
        ($shown.Status -eq 1 -and $shown.Said -eq 'Read the notice first: ccomem consent') "$($shown.Status) $($shown.Said)"
    Test-Stays $one 'before a yes to the notice'
    $shown = Invoke-Player $one @('-Do', 'agree')
    Test-That 'a yes is kept' ($shown.Said -eq 'kept') $shown.Said
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('preview') $one
    Test-That 'after it there is a next step' ($shown.Said -match 'This PC is not linked') "$($shown.Status) $($shown.Said)"
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('status') $one
    Test-That 'the app finds the reader, and that it hears the game' `
        ($shown.Said -match 'Reader: it runs\.' -and $shown.Said -match 'whose messages it hears: 1, ') $shown.Said
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @() $one
    Test-That 'the app says what comes next' ($shown.Said -match 'ccomem link') $shown.Said
    Test-Stays $one 'without a link'

    $process = Get-Process -Id (Get-Reader).ProcessId
    Write-Line "the reader so far: $([math]::Round($process.CPU, 2)) s of processor time, $([math]::Round($process.WorkingSet64 / 1MB, 1)) MB"
}

Invoke-Part 'Other programs read the game' {
    $asked = Invoke-Player $one @('-Do', 'ask', '-Pipe', 'ccomem-raw', '-Requests', 'procs')
    Test-That 'there is no raw pipe' ($asked.Said -eq 'no such pipe') "$($asked.Status) $($asked.Said)"
    Invoke-Setup $Installed @('raw', 'on')
    Test-Registered 'Auto' 'Running' 'service'
    $asked = Invoke-Player $one @('-Do', 'ask', '-Pipe', 'ccomem-raw', '-Requests', "procs;where $client", '-Until', '"hero": "')
    $there = $asked.Said -match '"hero": "([0-9a-f]+)"'
    Test-That 'the raw pipe finds the game client' $there $asked.Said
    $read = "procs;read $client $($Matches[1]) 8"
    $asked = Invoke-Player $one @('-Do', 'ask', '-Pipe', 'ccomem-raw', '-Requests', $read)
    Test-That 'and reads it' ($asked.Said -match 'bytes [0-9a-f]{16}') $asked.Said
    $asked = Invoke-Player $two @('-Do', 'ask', '-Pipe', 'ccomem-raw', '-Requests', $read)
    Test-That 'but not for another account' `
        ($asked.Said -match 'not-allowed' -and $asked.Said -match '"procs": \[\]') $asked.Said
    Invoke-Setup $Installed @('raw', 'off')
    $asked = Invoke-Player $one @('-Do', 'ask', '-Pipe', 'ccomem-raw', '-Requests', 'procs')
    Test-That 'it is gone again' ($asked.Said -eq 'no such pipe') "$($asked.Status) $($asked.Said)"
}

Invoke-Part 'An install while the app is open' {
    $before = (Get-Reader).ProcessId
    $open = Start-Program (Join-Path $Programs 'ccomem.exe') @('consent') $one
    Invoke-Setup $Setup @('install', 'service=auto') 12
    Test-That 'the app was open all the time' (-not $open.HasExited)
    Test-That 'the reader went on all the time' ($before -and (Get-Reader).ProcessId -eq $before) $before
    $open.Kill()
    $open.WaitForExit()
    Test-Files
}

Invoke-Part 'Installed again, starting when asked' {
    $game.StandardInput.Close()
    Test-That 'the stand-in game ends' ($game.WaitForExit(20000))
    Invoke-Setup $Setup @('install', 'service=manual')
    Test-Files
    Test-Registered 'Manual' 'Stopped' 'service --on-demand'
    Test-StartMenu
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('status') $one
    Test-That 'the app starts the service by itself' ($shown.Said -match 'Reader: it runs\.') $shown.Said
    $asked = Invoke-Player $one @('-Do', 'ask', '-Requests', 'book')
    Test-That 'the character is still known, and not online' `
        ($asked.Said -match '"online": \[\]' -and $asked.Said -match '"name":"Alpha"' -and `
            $asked.Said -match '"uid":7300003') $asked.Said
    $seconds = Wait-Ended 60
    $reader = Get-Reader
    Test-That 'it ends by itself 30 s after the last question' `
        ($reader.State -eq 'Stopped' -and $reader.ExitCode -eq 0 -and $seconds -gt 20 -and $seconds -lt 45) `
        "$seconds s, $($reader.State), $($reader.ExitCode)"
}

Invoke-Part 'Installed again, without a service' {
    Invoke-Setup $Setup @('install', 'service=none')
    Test-SearchPath
    Test-StartMenu
    Test-That 'there is no service' (-not (Get-Reader))
    # Nobody can start a reader again that the person starts, and setup's number says so.
    Invoke-Setup $Installed @('raw', 'off') 52
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('status') $one
    Test-That 'the app says how to start the reader' ($shown.Said -match 'The reader is not running') $shown.Said
    $asReader = Start-Program (Join-Path $Programs 'ccomem-reader.exe') @('prompt')
    $asked = Invoke-Player $one @('-Do', 'ask', '-Requests', 'book')
    Test-That 'the reader answers without a service' ($asked.Said -match '"name":"Alpha"') $asked.Said
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $ended = $asReader.WaitForExit(60000)
    $seconds = [math]::Round($clock.Elapsed.TotalSeconds, 1)
    Test-That 'and ends by itself 30 s later' ($ended -and $asReader.ExitCode -eq 0 -and $seconds -gt 20 -and $seconds -lt 45) "$seconds s"
}

Invoke-Part 'A reader that cannot start' {
    $taken = New-Object IO.Pipes.NamedPipeServerStream 'ccomem-data'
    try {
        # Setup's 5, with the 4 that the reader itself ends with: the name of its pipe is taken.
        Invoke-Setup $Setup @('install', 'service=auto') 0x2AF00405
    } finally {
        $taken.Dispose()
    }
    Test-Files
    Test-Registered 'Auto' 'Stopped' 'service'
    Test-That 'with the reader''s number for a pipe that is taken' ((Get-Reader).ServiceSpecificExitCode -eq 4)
    Test-That 'and Windows lists it as installed' (Test-Path $Entry)
    Test-SearchPath
    Test-StartMenu
}

Invoke-Part 'Repaired and removed from its own folder' {
    Invoke-Setup $Installed @('install', 'service=auto')
    Test-Files
    Test-Registered 'Auto' 'Running' 'service'
    Test-StartMenu
    Invoke-Setup $Installed @('raw', 'on')
    Invoke-Setup $Installed @('uninstall')
    Test-That 'the service is gone' (-not (Get-Reader))
    Test-That 'the data folder is gone' (-not (Test-Path $Data))
    Test-That 'Windows does not list it any more' (-not (Test-Path $Entry))
    Test-That 'nor the switch for other programs' (-not (Test-Path $Switch))
    Test-SearchPath $false
    Test-StartMenu $false
    $list = @(Get-ChildItem -LiteralPath $Programs -Force | ForEach-Object { $_.Name })
    $waiting = @(Get-AtRestart)
    Test-That 'only setup itself is left, and goes at the next restart' `
        (($list -join ' ') -eq 'ccomem-setup.exe.gone' -and $waiting.Count -eq 2) "$($list -join ' '); $($waiting -join ' ')"
}

Invoke-Part 'Installed and removed from outside' {
    Invoke-Setup $Setup @('install', 'service=auto')
    Test-Registered 'Auto' 'Running' 'service'
    $asked = Invoke-Player $one @('-Do', 'ask', '-Requests', 'book')
    Test-That 'the new reader knows nobody' ($asked.Said -match '"characters": \[\]') $asked.Said
    Invoke-Setup $Setup @('uninstall')
    Test-That 'nothing is left' (-not (Test-Anything))
    Invoke-Setup $Setup @('uninstall')
    Test-SearchPath $false
    Test-StartMenu $false
}

Invoke-Part 'A person installs it through the windows' {
    $running = Start-Program $Setup @() $person
    $said = Wait-Said $running 'I agree'
    Test-That 'the notice comes first' ($said -match 'cco\.ccoverwatch\.com') $said
    $said = Push-Once $running 'Cancel' 'Nothing was installed\.'
    Test-That 'a cancel there is said' ($said -match 'start setup again and click I agree\.') $said
    [void] (Push-Button $running 'Close')
    Test-Ended $running 1

    $running = Start-Program $Setup @() $person
    [void] (Push-Button $running 'I agree')
    $said = Push-Button $running 'Cancel'
    Test-That 'then the choices, with what each means' `
        ($said -match 'Start with Windows' -and $said -match 'at your own risk' -and $said -notmatch 'Home Assistant') $said
    $said = Push-Button $running 'Close'
    Test-That 'a cancel there is said too' `
        ($said -match 'Nothing was installed\.' -and $said -match 'start setup again and click Install\.') $said
    Test-Ended $running 1
    Test-That 'after both nothing is there' (-not (Test-Anything))

    $running = Start-Program $Setup @() $person
    $said = Push-Button $running 'I agree'
    Test-That 'the notice comes again' ($said -ne '')
    [void] (Push-Button $running 'Install')
    $said = Wait-Said $running 'Installing CCOmem\. .*takes up to a minute\.' 20
    Test-That 'a window stands there during the work' ($said -ne '') $said
    $said = Push-Button $running 'Close' 120
    Test-That 'then the last window' ($said -match 'CCOmem is installed\.' -and `
            $said -match 'You find CCOmem in the Start menu at any time\.' -and $said -match 'Open CCOmem') $said
    Test-Ended $running 0
    Test-Files
    Test-Registered 'Auto' 'Running' 'service'
    Test-SearchPath
    Test-StartMenu
    Test-Background 'Close starts it in the background, because it starts with Windows' @('run')
    $kept = Invoke-Player $person @('-Do', 'kept')
    Test-That 'their answers are kept' ($kept.Said -match '"agreed":true' -and `
            $kept.Said -match '"share":false' -and $kept.Said -match '"start":"windows"') $kept.Said
    Test-That 'the app starts when they sign in' ($kept.Said.Contains("at sign-in: `"$Programs\ccomemw.exe`" run"))
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('status') $person
    Test-That 'their app finds the reader, and no game' `
        ($shown.Said -match 'Reader: it runs\.' -and $shown.Said -match 'seen: 0, ') $shown.Said
    # Without the word for it, the header of the stand-in is its own, and no build of the game.
    $script:game = Start-Program (Join-Path $Place 'standin.exe') @() $person
    [void] $game.StandardOutput.ReadLine()
    $shown = Invoke-Program (Join-Path $Programs 'ccomem.exe') @('status') $person
    Test-That 'a build that it does not know is said by its numbers' `
        ($shown.Said -match 'Its numbers, for a report: [0-9a-f]{8} [0-9a-f]{8}\.' -and $shown.Said -notmatch 'Alpha') $shown.Said
    $game.StandardInput.Close()
    Test-That 'that stand-in game ends' ($game.WaitForExit(20000))
}

Invoke-Part 'Installed again over its open window' {
    $app = Open-App $person
    Test-Background 'the entry in the Start menu opens the window of the app that runs already' @('run')
    $running = Open-Setup 'install'
    $said = Push-Button $running 'I agree'
    Test-That 'setup begins with the notice again' ($said -match 'cco\.ccoverwatch\.com') $said
    [void] (Push-Button $running 'Install')
    $said = Push-Button $running 'Open CCOmem' 120
    Test-That 'setup ends the app whose window is open, and installs' `
        ($app.Program.HasExited -and $said -match 'CCOmem is installed\.') $said
    Test-Ended $running 0
    Test-Files
    Test-Registered 'Auto' 'Running' 'service'
    Test-StartMenu
    Test-Background 'Open CCOmem starts one that opens its window, and no second one' @('show')
}

Invoke-Part 'The window of CCOmem' {
    $app = Wait-App
    Test-That 'the window is called CCOmem' ($app.Title -ceq 'CCOmem') $app.Title
    $names = [Trial.Window]::Words($app.List)
    Test-That 'it lists five pages' ($names -ceq 'Status | Characters | Home Assistant | Log | Settings') $names
    # The notice was agreed to in setup, so the link is what comes next.
    Test-Page $app 'the page Status asks to link this PC' `
        'This PC is not linked to your account yet \| Link this PC \|'
    Open-Page $app 1
    Test-Page $app 'the page Characters opens' '^Which characters may be sent\? \| This PC is not linked'
    Open-Page $app 2
    Test-Page $app 'the page Home Assistant opens' '^Home Assistant \| Only for people who have Home Assistant'
    Open-Page $app 3
    Test-Page $app 'the page Log opens' '^What happened \| The newest stands at the top\.'
    Open-Page $app 4
    Test-Page $app 'the page Settings opens, and says that other programs cannot read the game' `
        '^Settings \| .*Other programs cannot read the game itself through CCOmem\. \| Let other programs read it \|'
    $said = Push-Once $app.Program 'Let other programs read it' 'CCOmem asks you now in a window of its own' 20
    Test-That 'the page says that a question comes' ($said -ne '')
    $running = Wait-Setup
    $said = Push-Button $running 'Cancel'
    Test-That 'setup asks whether other programs may read the game' `
        ($said -match 'Let other programs read the game through CCOmem\?') $said
    Test-Ended $running 1
    Test-Page $app 'after Cancel the page says that nothing was changed' `
        'Nothing was changed\. .*Other programs cannot read the game itself through CCOmem\.'
    Test-That 'and the switch is not there' (-not (Test-Path $Switch))

    Close-App $app
    $said = Push-Button $app.Program 'OK' 20
    Test-That 'the first X says that a step is missing' `
        ($said -match 'CCOmem is not ready yet\. .*agreed to the notice and linked this PC\.') $said
    $again = Open-App $person
    Test-That 'the entry in the Start menu brings the same window back' ($again.Window -eq $app.Window)
    Test-Background 'and the second app that it started has ended' @('show')
    Close-App $app
    Start-Sleep -Seconds 2
    $said = Get-Said $app.Program
    Test-That 'the second X tells nothing' (-not $said) $said
    $app = Open-App $person
    Test-Stop $app.Program $person 'while its window is open'

    $app = Open-App $person
    Open-Page $app 4
    [void] (Push-Button $app.Program 'Quit CCOmem' 20)
    Test-That 'Quit CCOmem under Settings ends it' ($app.Program.WaitForExit(15000))
}

Invoke-Part 'The window where nobody agreed' {
    $app = Open-App $two
    Test-Page $app 'the page Status asks to read the notice first' `
        'First read what happens with your data \| Read the notice \| CCOmem reads and sends nothing before'
    Close-App $app
    $said = Wait-Said $app.Program 'CCOmem is not ready yet\.' 20
    Test-That 'every account is told at its own first X' ($said -ne '') $said
    Test-Stop $app.Program $two 'while that stands open'
    $app = Open-App $two
    $said = Push-Once $app.Program 'Read the notice' 'I agree \| Cancel' 20
    Test-That 'the notice opens' ($said -match 'what happens with your data \| .*cco\.ccoverwatch\.com') $said
    Test-Stop $app.Program $two 'while the notice stands open'
    $kept = Invoke-Player $two @('-Do', 'kept')
    Test-That 'a notice that is closed in this way is no yes' `
        ($kept.Said -match '^settings: ' -and $kept.Said -notmatch '"agreed":true') $kept.Said
}

Invoke-Part 'Removed through its window' {
    $app = Open-App $person
    Open-Page $app 4
    [void] (Push-Once $app.Program 'Let other programs read it' 'CCOmem asks you now in a window of its own' 20)
    $running = Wait-Setup
    [void] (Push-Button $running 'Allow it')
    $said = Push-Button $running 'Close' 120
    Test-That 'after Allow it other programs can read the game' `
        ($said -match 'Other programs can now read the game through CCOmem\.' -and (Test-Path $Switch)) $said
    Test-Ended $running 0
    Test-Page $app 'and the page Settings says so' `
        'can read the game itself through CCOmem, received chat included\. \| Do not allow it any more'

    $running = Open-Setup 'uninstall'
    $said = Push-Button $running 'Cancel'
    Test-That 'setup asks before it removes' `
        ($said -match 'Remove CCOmem from this PC\?' -and $said -match 'Also unlink this PC') $said
    Test-Ended $running 1
    Test-Background 'after Cancel the app is still there' @('show')

    $opens = 'Nothing is removed before you click Remove there\.'
    $said = Push-Once $app.Program 'Remove CCOmem from this PC' $opens 20
    Test-That 'the button under Settings opens setup' ($said -ne '')
    $running = Wait-Setup
    [void] (Push-Button $running 'Cancel')
    Test-Ended $running 1
    Test-Page $app 'after Cancel the page says that nothing was changed' 'Nothing was changed\.'
    Test-Background 'and the app goes on' @('show')
    [void] (Push-Once $app.Program 'Remove CCOmem from this PC' $opens 20)
    $running = Wait-Setup
    $said = Push-Button $running 'Remove'
    Test-That 'setup asks there too' ($said -match 'Remove CCOmem from this PC\?') $said
    $said = Push-Button $running 'Close' 120
    Test-That 'then it is removed, and setup has ended the app' `
        ($app.Program.HasExited -and $said -match 'CCOmem is removed from this PC\.') $said
    Test-Ended $running 0
    Test-That 'and no service runs and nothing is listed' (-not (Test-Anything $Data, $Entry, $Switch))
    Test-Background 'nor does the app run any more' @()
    Test-SearchPath $false
    Test-StartMenu $false
    $kept = Invoke-Player $person @('-Do', 'kept')
    Test-That 'their own file stays, and nothing starts at sign-in' `
        ($kept.Said -match '"agreed":true' -and $kept.Said -match 'at sign-in: none') $kept.Said
}

Invoke-Part 'What Windows noted' {
    if ($game -and -not $game.HasExited) {
        $game.Kill()
    }
    $system = @{ LogName = 'System'; ProviderName = 'Service Control Manager'; StartTime = $Began; Level = 1, 2, 3 }
    $notes = @(Get-WinEvent -FilterHashtable $system -ErrorAction SilentlyContinue | Where-Object { $_.Message -match 'CCO' })
    $crashes = @{ LogName = 'Application'; StartTime = $Began; Level = 1, 2 }
    $notes += @(Get-WinEvent -FilterHashtable $crashes -ErrorAction SilentlyContinue | Where-Object { $_.Message -match 'ccomem' })
    Test-That 'one error, for the reader that could not start, and no crash' `
        ($notes.Count -eq 1 -and $notes[0].Id -eq 7024) (($notes | ForEach-Object { "$($_.Id) $($_.Message)" }) -join ' ')
}

$minutes = [math]::Round(((Get-Date) - $Began).TotalMinutes, 1)
Write-Line "looked at $Looked things in $minutes minutes, not so: $($Bad.Count)"
Write-Seen -All
if ($Bad.Count -gt 0) {
    Write-Note 'error' 'The trial of setup found this' $Bad
    exit 1
}
Write-Host 'The trial of setup went through.'
exit 0
