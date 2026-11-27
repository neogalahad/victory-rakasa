param(
    [Parameter(Mandatory=$true)][string]$GameDirectory,
    [string]$DataRoot = (Join-Path $env:LOCALAPPDATA 'victory-rakasa'),
    [string]$ExecutablePath = '',
    [string]$DlssDirectory = $env:VICTORY_DLSS_DIR,
    [string]$DxcDirectory = '',
    [string]$CacheDirectory = '',
    [switch]$PerformanceBuild,
    [switch]$WarmUsedPipelines,
    [ValidateSet('Own','Profile','DLSS')][string]$Upscaler = 'Profile',
    [ValidateSet(0,1)][int]$MaskedPatch = 1,
    [ValidateSet(0,1)][int]$MeshLaunch = 1,
    [ValidateRange(1,16)][int]$PipelineWorkers = 2,
    [ValidateRange(1,32)][int]$RecordingThreads = 6,
    [ValidateSet(0,1)][int]$DeferredRecording = 0,
    [ValidateRange(0.2,1.0)][double]$RenderScale = 0.5,
    [ValidateSet(16,32,64)][int]$PoolMB = 16,
    [ValidateRange(128,4096)][int]$CardBuffersMB = 1024,
    [ValidateRange(64,16384)][int]$CardBufferMinKB = 1024,
    [ValidateRange(500,10000)][int]$PipelineWaitMs = 10000,
    [ValidateRange(0,8192)][int]$TargetReserveMB = 1024,
    [ValidateRange(0,4096)][int]$WindowsBarMB = 1536,
    [ValidateSet("0","1","slots","all")][string]$PageWrites = "all",
    [ValidateRange(0,3)][int]$TextureMipDrop = 1,
    [ValidateSet(0,1,2)][int]$TextureKeepShown = 0,
    [ValidateSet(64,128,256,512,1024,2048,4096)][int]$WindowKB = 4096,
    [switch]$KeepGpuAwake,
    [switch]$FastTextureReads = $true,
    [switch]$QualitySync,
    [ValidateSet(0,1)][int]$DataIntegrity = 1,
    [ValidateRange(1,64)][int]$PickedScanMB = 8,
    [switch]$GpuTiming,
    [switch]$D3D12Debug,
    [switch]$DiagnosticCapture,
    [switch]$ColorTrace
)
$ErrorActionPreference = 'Stop'
if ($Upscaler -in @('Profile','DLSS')) {
    # The shipping provider contains fixed 1280x720 -> 1920x1080 tables.
    # A half-scale allocation made context creation fail and later divided by zero.
    if ([math]::Abs($RenderScale - (2.0 / 3.0)) -gt 0.001) {
        Write-Host 'Profile upscaler uses fixed 1280x720; using render scale 2/3.'
    }
    $RenderScale = 2.0 / 3.0
}
$source = $PSScriptRoot
# The optimized build includes optional DLSS but also runs Own/Profile.
$exe = Join-Path $source 'target\dlss\victory.exe'
if ($DiagnosticCapture -or $ColorTrace -or $D3D12Debug -or $GpuTiming) {
    $exe = Join-Path $source 'target\diag\victory.exe'
}
if ($ExecutablePath) { $exe = [IO.Path]::GetFullPath($ExecutablePath) }
elseif (!(Test-Path -LiteralPath $exe) -and $Upscaler -ne 'DLSS' -and !($GpuTiming -or $D3D12Debug -or $DiagnosticCapture -or $ColorTrace)) {
    $exe = Join-Path $source 'target\perf\victory.exe'
}
if ($Upscaler -eq 'DLSS') {
    if (!$DlssDirectory -or !(Test-Path -LiteralPath (Join-Path $DlssDirectory 'nvngx_dlss.dll'))) {
        throw 'DLSS needs your separately obtained NVIDIA DLL: supply -DlssDirectory and use a build with --features dlss.'
    }
}
$gameExe = Join-Path ([IO.Path]::GetFullPath($GameDirectory)) 'game_scarlett_master.exe'
if (!(Test-Path -LiteralPath $gameExe -PathType Leaf)) { throw "Game executable missing: $gameExe" }
$DataRoot = [IO.Path]::GetFullPath($DataRoot)
if ($DataRoot.TrimEnd('\').StartsWith($source.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase) -or $DataRoot -eq $source) { throw 'DataRoot must be outside the repository.' }
New-Item -ItemType Directory -Force (Join-Path $DataRoot 'diagnostics') | Out-Null
$launcher = Join-Path $source 'Play-VIctory.cmd'
if (!(Test-Path -LiteralPath $exe)) { throw "Missing build: $exe" }
if (Get-Process victory -ErrorAction SilentlyContinue | Where-Object { $_.Path -in @((Join-Path $source 'target\release\victory.exe'), (Join-Path $source 'target\diag\victory.exe'), (Join-Path $source 'target\perf\victory.exe'), (Join-Path $source 'target\dlss\victory.exe')) }) {
    throw 'victory-rakasa is already running. Close that instance before starting another.'
}
$env:VICTORY_GAME_DIR = [IO.Path]::GetFullPath($GameDirectory)
$env:VICTORY_CACHE_DIR = Join-Path $DataRoot 'cache'
if ($CacheDirectory) { $env:VICTORY_CACHE_DIR = [IO.Path]::GetFullPath($CacheDirectory) }
$env:VICTORY_DATA_DIR = Join-Path $DataRoot 'data'
if ($DxcDirectory) {
    $env:VICTORY_DXIL = Join-Path ([IO.Path]::GetFullPath($DxcDirectory)) 'dxil.dll'
    $env:VICTORY_PC_DXC = Join-Path ([IO.Path]::GetFullPath($DxcDirectory)) 'dxc.exe'
    if (!(Test-Path -LiteralPath $env:VICTORY_DXIL) -or !(Test-Path -LiteralPath $env:VICTORY_PC_DXC)) { throw 'DxcDirectory needs dxc.exe and dxil.dll.' }
}
# Compiler concurrency protects host RAM; these are not GPU memory quotas.
$env:VICTORY_PIPELINE_WORKERS = "$PipelineWorkers"
$env:VICTORY_THIN_THREADS = "$RecordingThreads"
$env:VICTORY_JOIN_PARTS = "$RecordingThreads"
$env:VICTORY_THIN = "$DeferredRecording"
$env:VICTORY_RENDER_SCALE = $RenderScale.ToString([System.Globalization.CultureInfo]::InvariantCulture)
# Profile leaves the title's original upscaler choice intact (Series S
# selects its existing FidelityFX path). This is not a new FSR integration.
$env:VICTORY_OWN_UPSCALER = if ($Upscaler -eq 'Own') { '1' } else { '0' }
$env:VICTORY_UPSCALE = if ($Upscaler -eq 'DLSS') { 'dlss' } else { '' }
if ($DlssDirectory) { $env:VICTORY_DLSS_DIR = [IO.Path]::GetFullPath($DlssDirectory) }
$env:VICTORY_PIPELINE_COMPUTE_WAIT = '1'
$env:VICTORY_MASKED_PATCH = "$MaskedPatch"
$env:VICTORY_PATCH_LEAN = "1"
$env:VICTORY_HELPER_PRIORITY = "1"
$env:VICTORY_RAW_VIEW_CLAMP = "1"
$env:VICTORY_MESH_LAUNCH = "$MeshLaunch"
$env:VICTORY_POOL_MB = "$PoolMB"
$env:VICTORY_CARD_BUFFERS_MB = "$CardBuffersMB"
$env:VICTORY_CARD_BUFFERS_MIN_KB = "$CardBufferMinKB"
$env:VICTORY_PIPELINE_WAIT_MS = "$PipelineWaitMs"
$env:VICTORY_CARD_ROOM_FOR_TARGETS_MB = "$TargetReserveMB"
$env:VICTORY_TEXTURE_MIP_DROP = "$TextureMipDrop"
$env:VICTORY_KEEP_SHOWN = "$TextureKeepShown"
$env:VICTORY_WINDOW_KB = "$WindowKB"
# GPU_UPLOAD windows are admitted only below 80% of the DXGI budget, and
# fall back to system memory when the adapter does not support them.
$env:VICTORY_WINDOWS_BAR_MB = "$WindowsBarMB"
# Requeue streamed textures after DirectStorage and plain-read completion,
# even when bytes arrived through aliases the CPU write guard cannot see.
$env:VICTORY_PAGE_WRITES = $PageWrites
# Preserve full pipeline recipes so `victory warm --used` can prepare
# native host PSOs outside the game, not only translate shader containers.
$env:VICTORY_PIPELINE_BOOK = '1'
# Timing works without the debug layer, DRED, or heavy target capture.
if ($GpuTiming) { $env:VICTORY_GPU_TIMING = '1' }
else { Remove-Item Env:VICTORY_GPU_TIMING -ErrorAction SilentlyContinue }
if ($D3D12Debug) { $env:VICTORY_D3D12_DEBUG = '1' }
else { Remove-Item Env:VICTORY_D3D12_DEBUG -ErrorAction SilentlyContinue }
Remove-Item Env:VICTORY_SKIP_PIPELINES -ErrorAction SilentlyContinue
$env:VICTORY_CARD_AWAKE = if ($KeepGpuAwake) { '1' } else { '0' }
# Do not read texture bytes while the title's virtual mappings are changing.
$env:VICTORY_TEXTURE_NO_WAIT = if ($FastTextureReads) { '1' } else { '0' }
# NVIDIA's quality preset also serializes card readbacks; texture waiting alone
# does not test whether asynchronous feedback is responsible for bad materials.
$env:VICTORY_RELAY = if ($QualitySync) { '1' } else { '2' }
$env:VICTORY_CARD_STEPS = if ($QualitySync) { '0' } else { '2' }
# Keep submission copies separate, and validate asynchronous readbacks
# before they can overwrite newer game data. Local copies retain the
# existing CardBuffersMB cap; CARD_ALL may add system-memory fallback copies.
$env:VICTORY_CARD_ALL = "$DataIntegrity"
$env:VICTORY_RELAY_COPY = if ($DataIntegrity -and !$QualitySync) { '1' } else { '0' }
$env:VICTORY_FETCH_CHECK = "$DataIntegrity"
# Stage 1 discovers writes but deliberately does not land them. Stage 2
# returns discovered writes to game memory. Scan a bounded slice per frame.
$env:VICTORY_PICKED_WRITES = if ($DataIntegrity) { '2' } else { '0' }
$env:VICTORY_PICKED_MB = "$PickedScanMB"
# The full up-copy audit is a diagnostic scan, not needed for correction.
$env:VICTORY_UPCOPY_CHECK = '0'
if ($QualitySync) { $env:VICTORY_TEXTURE_NO_WAIT = '0' }
$env:VICTORY_LOG = 'info'
$env:VICTORY_RUNNER = $exe
$captureFolder = $null
if ($DiagnosticCapture -or $ColorTrace) {
    $captureFolder = Join-Path $DataRoot ('diagnostics\render-capture-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
    New-Item -ItemType Directory -Path $captureFolder -Force | Out-Null
    $env:VICTORY_CAPTURE = $captureFolder
    $env:VICTORY_CAPTURE_WORLD = '1'
    $env:VICTORY_DUMP_TARGETS = '1'
    $env:VICTORY_DUMP_SOURCES = '1'
    if ($ColorTrace) {
        $env:VICTORY_COLOR_TRACE = '1'
        Remove-Item Env:VICTORY_CAPTURE_WORLD,Env:VICTORY_DUMP_TARGETS,Env:VICTORY_DUMP_SOURCES -ErrorAction SilentlyContinue
    } else {
        Remove-Item Env:VICTORY_COLOR_TRACE -ErrorAction SilentlyContinue
    }
    # Frame readbacks can exceed the title's CPU watchdog; this is capture-only.
    $env:VICTORY_NO_WATCHDOG = '1'
}
else {
    Remove-Item Env:VICTORY_CAPTURE,Env:VICTORY_CAPTURE_WORLD,Env:VICTORY_DUMP_TARGETS,Env:VICTORY_DUMP_SOURCES,Env:VICTORY_COLOR_TRACE,Env:VICTORY_NO_WATCHDOG -ErrorAction SilentlyContinue
}
$log = Join-Path $DataRoot ('diagnostics\victory-rakasa-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.log')
$memoryLog = [System.IO.Path]::ChangeExtension($log, 'memory.csv')
$metadataLog = [System.IO.Path]::ChangeExtension($log, 'json')
$warmLog = $null
if ($WarmUsedPipelines) {
    $warmLog = [System.IO.Path]::ChangeExtension($log, 'warm.log')
    Write-Host "Preparing previously used pipelines before starting the game: $warmLog"
    $savedErrorPreference = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & $exe warm --jobs $PipelineWorkers --used 2>&1 | Tee-Object -FilePath $warmLog
        $warmExit = $LASTEXITCODE
    } finally { $ErrorActionPreference = $savedErrorPreference }
    if ($warmExit -ne 0) { throw "Pipeline preparation failed ($warmExit); see $warmLog" }
}
$sha = [System.Security.Cryptography.SHA256]::Create()
try { $binaryHash = ([BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes($exe)))).Replace('-','').ToLowerInvariant() }
finally { $sha.Dispose() }
[pscustomobject]@{
    Time = (Get-Date).ToString('o'); Executable = $exe; Sha256 = $binaryHash
    GpuTiming = [bool]$GpuTiming
    PerformanceBuild = [bool]$PerformanceBuild
    UpscalerSelection = $Upscaler
    MaskedPatch = $MaskedPatch; MeshLaunch = $MeshLaunch
    PatchLean = $env:VICTORY_PATCH_LEAN; HelperPriority = $env:VICTORY_HELPER_PRIORITY; RawViewClamp = $env:VICTORY_RAW_VIEW_CLAMP
    WarmUsedPipelines = [bool]$WarmUsedPipelines; WarmLog = $warmLog
    PipelineWorkers = $PipelineWorkers; RecordingThreads = $RecordingThreads
    DeferredRecording = $DeferredRecording
    RenderScale = $RenderScale; PoolMB = $PoolMB; CardBuffersMB = $CardBuffersMB
    CardBufferMinKB = $CardBufferMinKB; PipelineWaitMs = $PipelineWaitMs
    TargetReserveMB = $TargetReserveMB
    TextureMipDrop = $TextureMipDrop
    TextureKeepShown = $TextureKeepShown
    WindowKB = $WindowKB
    WindowsBarMB = $WindowsBarMB
    PageWrites = $PageWrites
    D3D12Debug = [bool]$D3D12Debug
    KeepGpuAwake = [bool]$KeepGpuAwake; FastTextureReads = [bool]$FastTextureReads
    QualitySync = [bool]$QualitySync; TextureNoWait = $env:VICTORY_TEXTURE_NO_WAIT
    Relay = $env:VICTORY_RELAY; CardSteps = $env:VICTORY_CARD_STEPS
    DataIntegrity = $DataIntegrity; CardAll = $env:VICTORY_CARD_ALL
    RelayCopy = $env:VICTORY_RELAY_COPY; FetchCheck = $env:VICTORY_FETCH_CHECK
    PickedWrites = $env:VICTORY_PICKED_WRITES; PickedScanMB = $PickedScanMB
    DiagnosticCapture = [bool]$DiagnosticCapture; CaptureFolder = $captureFolder
    ColorTrace = [bool]$ColorTrace
    Cache = $env:VICTORY_CACHE_DIR; Data = $env:VICTORY_DATA_DIR
} | ConvertTo-Json | Set-Content -LiteralPath $metadataLog -Encoding UTF8
Write-Host "victory-rakasa 8 GB profile; Series S; pipeline workers=$PipelineWorkers; recording threads=$RecordingThreads"
Write-Host "Internal render scale=$RenderScale; upscaler selection=$Upscaler; pool=$PoolMB MiB; local buffer copies=$CardBuffersMB MiB from $CardBufferMinKB KiB"
Write-Host "Pipeline wait=$PipelineWaitMs ms per frame; artificial GPU load=$KeepGpuAwake"
Write-Host "Large sampled textures: omit $TextureMipDrop top mip levels (experimental; GPU writes preserved)"
Write-Host "Retain previous texture while replacement loads: $TextureKeepShown"
Write-Host "GPU_UPLOAD window cap: $WindowsBarMB MiB (supported adapters only); streaming write notifications: $PageWrites"
Write-Host "Sized buffer-view copy window grid: $WindowKB KiB (unbounded views remain 4096 KiB)"
Write-Host "Texture no-wait=$env:VICTORY_TEXTURE_NO_WAIT; relay=$env:VICTORY_RELAY; card steps=$env:VICTORY_CARD_STEPS; quality sync=$QualitySync"
Write-Host "Data integrity=$DataIntegrity; separate buffer copies=$env:VICTORY_CARD_ALL; fetch check=$env:VICTORY_FETCH_CHECK; picked-write landing=$env:VICTORY_PICKED_WRITES; scan=$PickedScanMB MiB/frame"
if ($DiagnosticCapture) { Write-Host "Diagnostic target capture: $captureFolder (capture frame times are not gameplay benchmarks)" }
Write-Host "Separate title data: $env:VICTORY_DATA_DIR"
Write-Host "Live log: $log"
Write-Host "Memory samples: $memoryLog; launch metadata: $metadataLog"
$sampler = Start-Job -FilePath (Join-Path $source 'scripts\Watch-Memory.ps1') -ArgumentList 0,$memoryLog,10,0,$exe
$logWriter = [System.IO.StreamWriter]::new($log, $false, [System.Text.UTF8Encoding]::new($false))
$logWriter.AutoFlush = $true
$logWriter.WriteLine("Launch metadata: $metadataLog")
Push-Location -LiteralPath $source
try {
    $ErrorActionPreference = 'Continue'
    & $launcher 'pareto-residency' 2>&1 | ForEach-Object {
        $logWriter.WriteLine($_.ToString())
        Write-Output $_
    }
    $runExit = $LASTEXITCODE
}
finally {
    Pop-Location
    $logWriter.Dispose()
    if ($sampler) {
        Stop-Job $sampler -ErrorAction SilentlyContinue
        $samplerErrors = @()
        Receive-Job $sampler -ErrorAction SilentlyContinue -ErrorVariable samplerErrors | Out-Null
        if ($samplerErrors.Count) { Write-Warning "Memory sampler reported an error; inspect $memoryLog" }
        Remove-Job $sampler -Force -ErrorAction SilentlyContinue
    }
}
exit $runExit
