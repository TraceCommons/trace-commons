# Launch the app many times and count how many launches die by themselves.
#
# A startup crash that hits some launches and not others is invisible to a
# single launch check. This starts the app -Count times, waits -Seconds each
# time, and records the exit code of every launch that ended before it was
# stopped. It exits 1 if any did.
#
# Run it in an interactive session (the app needs a desktop), on a machine
# whose app state can be thrown away: without TRACE_COMMONS_SAMPLE the app
# starts its real daemon. It stops only the processes it started, and it never
# signs in, enrolls or shares.
#
# With -DumpDir, Windows Error Reporting writes a full dump of each crash there
# (HKLM LocalDumps, needs administrator). With -PageHeap, the app runs under
# full page heap, so a heap overrun or use after free faults at the
# instruction that does it instead of at some later allocation. Both registry
# settings are removed at the end. A dump holds the process's whole memory:
# never upload one.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)] [string] $Exe,
    [int] $Count = 40,
    [int] $Seconds = 10,
    # The sample set and first-run step, Debug builds only; empty for neither.
    [string] $Sample = '',
    [string] $Step = '',
    [string] $DumpDir = '',
    [switch] $PageHeap,
    [int] $StopAfterCrashes = 0
)

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
$name = Split-Path $Exe -Leaf
$ifeo = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\$name"
$wer = "HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\$name"
foreach ($key in @($ifeo, $wer)) {
    if (($PageHeap -or $DumpDir) -and (Test-Path $key)) { throw "$key already exists; refusing to change it." }
}

$env:TRACE_COMMONS_SAMPLE = if ($Sample) { $Sample } else { $null }
$env:TRACE_COMMONS_FIRST_RUN_STEP = if ($Step) { $Step } else { $null }
$crashes = 0
$ran = 0
try {
    if ($DumpDir) {
        New-Item -ItemType Directory -Force $DumpDir | Out-Null
        New-Item -Force $wer | Out-Null
        New-ItemProperty $wer DumpFolder -PropertyType ExpandString -Value $DumpDir | Out-Null
        New-ItemProperty $wer DumpType -PropertyType DWord -Value 2 | Out-Null
        New-ItemProperty $wer DumpCount -PropertyType DWord -Value 6 | Out-Null
    }
    if ($PageHeap) {
        New-Item -Force $ifeo | Out-Null
        New-ItemProperty $ifeo GlobalFlag -PropertyType DWord -Value 0x02000000 | Out-Null
        New-ItemProperty $ifeo PageHeapFlags -PropertyType DWord -Value 3 | Out-Null
    }

    for ($i = 1; $i -le $Count; $i++) {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $app = Start-Process -FilePath $Exe -WorkingDirectory (Split-Path $Exe) -PassThru
        # Without this, ExitCode reads null once the process has gone.
        $null = $app.Handle
        $ran++
        if ($app.WaitForExit($Seconds * 1000)) {
            $crashes++
            Write-Host ('launch {0,3}: ENDED 0x{1:x8} after {2:n1} s' -f $i, $app.ExitCode, $clock.Elapsed.TotalSeconds)
            if ($StopAfterCrashes -gt 0 -and $crashes -ge $StopAfterCrashes) { break }
        }
        else {
            $app.Refresh()
            Write-Host ('launch {0,3}: alive, window "{1}"' -f $i, $app.MainWindowTitle)
            $app.Kill()
            $app.WaitForExit()
        }
    }
}
finally {
    if ($PageHeap) { Remove-Item -Force $ifeo -ErrorAction SilentlyContinue }
    if ($DumpDir) { Remove-Item -Force $wer -ErrorAction SilentlyContinue }
}

Write-Host "RESULT $crashes of $ran launches ended by themselves (sample='$Sample' step='$Step' pageheap=$PageHeap)"
if ($crashes -gt 0) { exit 1 }
exit 0
