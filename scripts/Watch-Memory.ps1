param(
    [int]$ProcessId = 0,
    [Parameter(Mandatory=$true)][string]$CsvPath,
    [ValidateRange(1,60)][int]$IntervalSeconds = 10,
    [ValidateRange(0,100000)][int]$MaxSamples = 0,
    [string]$ExecutablePath
)
$ErrorActionPreference = 'Stop'
$exe = if ($ExecutablePath) { $ExecutablePath }
    else { Join-Path $PSScriptRoot '..\target\perf\victory.exe' }
# A launcher may start this just before the game process appears.
$deadline = (Get-Date).AddSeconds(120)
do {
    $target = if ($ProcessId -gt 0) { Get-Process -Id $ProcessId -ErrorAction SilentlyContinue }
        else { Get-Process victory -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Select-Object -First 1 }
    if ($target) { break }
    if ($ProcessId -gt 0 -or (Get-Date) -ge $deadline) { return }
    Start-Sleep -Milliseconds 500
} while ($true)
if ($target.Path -ne $exe) { throw 'The selected process is not the selected victory executable.' }
$ProcessId = $target.Id
$started = $target.StartTime.Ticks
$samples = 0
while ($true) {
    $target = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    if (!$target -or $target.StartTime.Ticks -ne $started) { break }
    $memory = Get-CimInstance Win32_PerfFormattedData_PerfOS_Memory -ErrorAction SilentlyContinue
    # These are system-wide disk counters, not proof that the game caused
    # every read. Keep the asset drive and OS/page-in drive separate.
    $diskSamples = @(Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk -ErrorAction SilentlyContinue)
    $assetDisk = $diskSamples | Where-Object { $_.Name -match '(^| )E:( |$)' } | Select-Object -First 1
    $systemDisk = $diskSamples | Where-Object { $_.Name -match '(^| )C:( |$)' } | Select-Object -First 1
    $gpu = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -like "pid_${ProcessId}_*" })
    [pscustomobject]@{
        Time = (Get-Date).ToString('o')
        ProcessId = $ProcessId
        WorkingSetMiB = [math]::Round($target.WorkingSet64 / 1MB, 1)
        PrivateCommitMiB = [math]::Round($target.PrivateMemorySize64 / 1MB, 1)
        SystemAvailablePhysicalMiB = if ($memory) { $memory.AvailableMBytes } else { $null }
        SystemAvailableCommitMiB = if ($memory) { [math]::Round(($memory.CommitLimit - $memory.CommittedBytes) / 1MB, 1) } else { $null }
        # System-wide disk-backed page-ins; page faults alone also count
        # cheap soft faults and cannot establish paging as the bottleneck.
        SystemPagesInputPerSec = if ($memory) { $memory.PagesInputPersec } else { $null }
        SystemPageReadsPerSec = if ($memory) { $memory.PageReadsPersec } else { $null }
        SystemPagesOutputPerSec = if ($memory) { $memory.PagesOutputPersec } else { $null }
        AssetDiskReadMiBPerSec = if ($assetDisk) { [math]::Round($assetDisk.DiskReadBytesPersec / 1MB, 2) } else { $null }
        AssetDiskQueueLength = if ($assetDisk) { $assetDisk.CurrentDiskQueueLength } else { $null }
        SystemDiskReadMiBPerSec = if ($systemDisk) { [math]::Round($systemDisk.DiskReadBytesPersec / 1MB, 2) } else { $null }
        SystemDiskQueueLength = if ($systemDisk) { $systemDisk.CurrentDiskQueueLength } else { $null }
        GpuDedicatedMiB = if ($gpu.Count) { [math]::Round(($gpu | Measure-Object DedicatedUsage -Sum).Sum / 1MB, 1) } else { $null }
        GpuSharedMiB = if ($gpu.Count) { [math]::Round(($gpu | Measure-Object SharedUsage -Sum).Sum / 1MB, 1) } else { $null }
        GpuCommittedMiB = if ($gpu.Count) { [math]::Round(($gpu | Measure-Object TotalCommitted -Sum).Sum / 1MB, 1) } else { $null }
    } | Export-Csv -LiteralPath $CsvPath -NoTypeInformation -Append -Encoding UTF8
    $samples++
    if ($MaxSamples -gt 0 -and $samples -ge $MaxSamples) { break }
    Start-Sleep -Seconds $IntervalSeconds
}
