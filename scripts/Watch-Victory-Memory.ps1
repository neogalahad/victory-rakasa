param(
    [ValidateRange(1,60)][int]$IntervalSeconds = 2,
    [string]$OutputPath = (Join-Path 'E:\GTA6\diagnostics' ('memory-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.csv'))
)
$ErrorActionPreference = 'Stop'
Write-Host "Waiting for victory.exe; CSV: $OutputPath"
$deadline = (Get-Date).AddMinutes(5)
do {
    $processes = @(Get-Process -Name victory -ErrorAction SilentlyContinue)
    if ($processes.Count) { break }
    Start-Sleep -Seconds 1
} while ((Get-Date) -lt $deadline)
if (!$processes.Count) { throw 'victory.exe did not start within five minutes.' }
$first = $true
$gpuAvailable = $true
while ($true) {
    $processes = @(Get-Process -Name victory -ErrorAction SilentlyContinue)
    if (!$processes.Count) { break }
    $memory = Get-CimInstance Win32_PerfFormattedData_PerfOS_Memory
    $os = Get-CimInstance Win32_OperatingSystem
    $gpu = @()
    if ($gpuAvailable) {
        try { $gpu = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUPROCESSMEMORY -ErrorAction Stop) }
        catch { $gpuAvailable = $false; Write-Warning 'GPU counters unavailable; GPU columns will remain empty.' }
    }
    foreach ($proc in $processes) {
        try { $proc.Refresh(); $private = $proc.PrivateMemorySize64; $working = $proc.WorkingSet64 } catch { continue }
        $samples = @($gpu | Where-Object { $_.Name -match ('^pid_' + $proc.Id + '_') })
        $row = [pscustomobject]@{
            Time = (Get-Date).ToString('o'); PID = $proc.Id
            PrivateMiB = [math]::Round($private / 1MB,1)
            WorkingSetMiB = [math]::Round($working / 1MB,1)
            AvailablePhysicalMiB = [math]::Round([double]$os.FreePhysicalMemory / 1024,1)
            SystemCommitMiB = [math]::Round([double]$memory.CommittedBytes / 1MB,1)
            SystemCommitLimitMiB = [math]::Round([double]$memory.CommitLimit / 1MB,1)
            PagesInputPerSec = $memory.PagesInputPersec
            GPUDedicatedMiB = $(if ($samples.Count) { [math]::Round([double](($samples | Measure-Object DedicatedUsage -Sum).Sum) / 1MB,1) } else { $null })
            GPUSharedMiB = $(if ($samples.Count) { [math]::Round([double](($samples | Measure-Object SharedUsage -Sum).Sum) / 1MB,1) } else { $null })
        }
        if ($first) { $row | Export-Csv -LiteralPath $OutputPath -NoTypeInformation -Encoding UTF8; $first = $false }
        else { $row | Export-Csv -LiteralPath $OutputPath -NoTypeInformation -Encoding UTF8 -Append }
    }
    Start-Sleep -Seconds $IntervalSeconds
}
Write-Host "Recording finished: $OutputPath"
