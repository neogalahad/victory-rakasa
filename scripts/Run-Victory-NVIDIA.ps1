param(
    [switch]$SeriesX,
    [switch]$FrameGen,
    [ValidateSet('auto','dlss','fsr')][string]$FgType = 'auto',
    [switch]$Preload,
    [ValidateSet('used','all','shaders','pipelines')][string]$PreloadMode = 'used',
    [switch]$RecordMemory,
    [switch]$D3D12Debug,
    # Diagnostics build, per-list GPU timestamps, no debug layer. Each list
    # runs on its own, so total FPS is lower: use for relative pass costs only.
    [switch]$GpuTiming,
    [switch]$KeepTitleWatchdog,
    [ValidateSet('off','dlaa','quality','balanced','performance')][string]$Dlss = 'quality',
    [switch]$WarmUsedPipelines,
    [switch]$PrepareOnly,
    [ValidateRange(0,3)][int]$TextureMipDrop = 1,
    [ValidateRange(0,8192)][int]$TargetReserveMB = 1024,
    [ValidateRange(1,16)][int]$PipelineWorkers = 2,
    [ValidateRange(1,32)][int]$RecordingThreads = 6,
    [ValidateRange(0,1024)][int]$WindowCardMB = 384,
    [ValidateRange(64,1024)][int]$CardBufferMinKB = 64,
    [ValidateRange(1,16)][int]$RefreshThreads = 4,
    [ValidateSet(0,1)][int]$DeferredRecording = 1,
    # Automatically presses Enter at the start screen so world loading begins,
    # and wires VICTORY_KEYS_FILE=E:\GTA6\diagnostics\victory-keys.txt.
    [bool]$AutoEnter = $true,
    # Avoid creating an unused FSR interpolation swapchain when FrameGen is off,
    # saving ~290 MB of VRAM budget and allowing Streamline's native DXGI present hook.
    [bool]$NoFrameGenReady = $true
)
$ErrorActionPreference = 'Stop'
# F1 preload restart asks through the inherited environment before we clear it.
if ($env:VICTORY_PRELOAD -eq '1') { $Preload = $true }
if ($PrepareOnly -and !$Preload) { $WarmUsedPipelines = $true }
$repo = Join-Path $PSScriptRoot 'tools\victory-nvidia-test'
$build = if ($D3D12Debug -or $GpuTiming) { 'diag' } else { 'release' }
$exe = Join-Path $repo "target\$build\victory.exe"
if (!(Test-Path -LiteralPath $exe)) { throw "Missing NVIDIA build: $exe" }
# F1 starts the replacement script while the previous process is exiting.
$previous = @(Get-Process victory -ErrorAction SilentlyContinue)
if ($previous) { $previous | Wait-Process -Timeout 15 -ErrorAction SilentlyContinue }
if (Get-Process victory -ErrorAction SilentlyContinue) { throw 'Close the other victory process before this test.' }
# Preserve the caller's environment; the upstream script clears VICTORY switches.
$memoryJob = $null
$saved = @{}
Get-ChildItem Env:VICTORY_* | ForEach-Object { $saved[$_.Name] = $_.Value }
try {
    Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item "Env:$($_.Name)" }
    $env:VICTORY_GAME_DIR = Join-Path $PSScriptRoot 'gta6'
    $env:VICTORY_CACHE_DIR = Join-Path $PSScriptRoot 'victory-data\nvidia-test\cache'
    $env:VICTORY_DATA_DIR = Join-Path $PSScriptRoot 'victory-data\nvidia-test\data'
    $env:VICTORY_FIDELITYFX_DIR = Join-Path $PSScriptRoot 'tools\fidelityfx-fg-runtime'
    $env:VICTORY_STREAMLINE_DIR = Join-Path $PSScriptRoot 'tools\nvidia-sdk\Streamline\bin\x64'
    # Match the upstream launcher's shader-cache fingerprint during prewarm.
    $env:VICTORY_EARLY_DEPTH = '1'
    # Match non-menu environment choices saved by F1 before prewarming.
    # The typed upstream launcher applies the same file, then -More.
    $menuFile = Join-Path $repo 'victory-settings.txt'
    if (Test-Path -LiteralPath $menuFile) {
        foreach ($line in Get-Content -LiteralPath $menuFile) {
            if ($line -match '^\s*(VICTORY_[A-Z0-9_]+)\s*=(.*)$') {
                $key = $Matches[1]; $value = $Matches[2].Trim()
                if ($key -eq 'VICTORY_MENU_PRELOAD_MODE' -and !$PSBoundParameters.ContainsKey('PreloadMode') -and $value -in @('used','all','shaders','pipelines')) { $PreloadMode = $value }
                if ($key -like 'VICTORY_MENU_*') { continue }
                if ($value) { Set-Item "Env:$key" $value }
                else { Remove-Item "Env:$key" -ErrorAction SilentlyContinue }
            }
        }
    }
    $more = @{
        VICTORY_MENU_PRELOAD_MODE = $PreloadMode
        VICTORY_PIPELINE_WORKERS = "$PipelineWorkers"
        VICTORY_THIN_THREADS = "$RecordingThreads"
        VICTORY_JOIN_PARTS = "$RecordingThreads"
        VICTORY_THIN = "$DeferredRecording"
        VICTORY_TEXTURE_MIP_DROP = "$TextureMipDrop"
        VICTORY_LEVELS_ON_DEMAND = '1'
        VICTORY_POOL_MB = '16'
        VICTORY_CARD_BUFFERS_MB = '1024'
        VICTORY_CARD_BUFFERS_MIN_KB = "$CardBufferMinKB"
        VICTORY_CARD_WINDOWS_MB = "$WindowCardMB"
        VICTORY_WINDOWS_LATE = '1'
        VICTORY_WIDE_THREADS = "$RefreshThreads"
        VICTORY_PASSES_HOT = '1'
        VICTORY_BUDGET_PACK = '1'
        VICTORY_KEEP_FREED = '0'
        VICTORY_SNAPSHOT_POOL = '8'
        VICTORY_LATE_WAIT_LISTS = '160'
        VICTORY_SAMPLER_ORDER = '1'
        VICTORY_CARD_STEPS_JOIN = '4096'
        VICTORY_TEXTURE_CEILING = '1'
        VICTORY_SLOT_EVICT = '1'
        VICTORY_WINDOW_EVICT = '1'
        # Native USB/Bluetooth HID DualSense plus one logical player device.
        VICTORY_DUALSENSE = '1'
        VICTORY_ONE_PAD = '1'
        VICTORY_WINDOWS_BAR_MB = '1536'
        VICTORY_WINDOW_KB = '4096'
        VICTORY_CARD_ROOM_FOR_TARGETS_MB = "$TargetReserveMB"
        VICTORY_KEEP_SHOWN = '0'
        VICTORY_PAGE_WRITES = 'all'
        VICTORY_TEXTURE_STAGE_MS = '16'
        VICTORY_TEXTURE_CATCHUP = '0'
        VICTORY_LIBRARY_STORE_LATER = '1'
        VICTORY_LIBRARY_SAVE_S = '60'
        VICTORY_QUEUE_MARKS = '1'
        VICTORY_QUEUE_BATCH = '1'
        VICTORY_HELPER_PRIORITY = '1'
        VICTORY_RAW_VIEW_CLAMP = '1'
        VICTORY_MASKED_PATCH = '1'
        VICTORY_PATCH_LEAN = '1'
        VICTORY_MESH_LAUNCH = '1'
        VICTORY_FILL_TITLE = '1'
        VICTORY_PLACED_ORDER = '1'
        VICTORY_TEXTURE_ROOM_PERCENT = '85'
        VICTORY_FETCH_CHECK = '1'
        VICTORY_PICKED_WRITES = '2'
        VICTORY_PICKED_MB = '8'
        VICTORY_DYNAMIC_WAIT = '1'
        VICTORY_THIN_GATE = '1'
        VICTORY_RT_FAULT_MB = '128'
        VICTORY_UPCOPY_CHECK = '0'
        VICTORY_DSTORAGE_WORKERS = '4'
        VICTORY_D3D12_DEBUG = $(if ($D3D12Debug) { '1' } else { '0' })
        VICTORY_D3D12_DRED = $(if ($D3D12Debug) { '1' } else { '0' })
        VICTORY_RAKASA_MENU_PLAY = $MyInvocation.MyCommand.Path
        VICTORY_RAKASA_MENU_ARGS = "-WarmUsedPipelines -TextureMipDrop $TextureMipDrop -TargetReserveMB $TargetReserveMB -PipelineWorkers $PipelineWorkers -RecordingThreads $RecordingThreads -WindowCardMB $WindowCardMB -CardBufferMinKB $CardBufferMinKB -RefreshThreads $RefreshThreads -DeferredRecording $DeferredRecording$(if ($D3D12Debug) { ' -D3D12Debug' })$(if ($GpuTiming) { ' -GpuTiming' })$(if ($RecordMemory) { ' -RecordMemory' })$(if ($KeepTitleWatchdog) { ' -KeepTitleWatchdog' })"

        VICTORY_PC_DXC = (Join-Path $PSScriptRoot 'tools\dxc-1.9.2609\bin\x64\dxc.exe')
        VICTORY_DXIL = (Join-Path $PSScriptRoot 'tools\dxc-1.9.2609\bin\x64\dxil.dll')
    }
    # The console watchdog deliberately crashes after a long stalled load.
    # The loader patches only the exact known build/signatures; GPU TDR stays on.
    # Presence alone turns timing on (and late waits off), so set it only when asked.
    if ($GpuTiming) { $more.VICTORY_GPU_TIMING = '1' }
    $keysFile = Join-Path $PSScriptRoot 'diagnostics\victory-keys.txt'
    if (!(Test-Path -LiteralPath $keysFile)) { Set-Content -LiteralPath $keysFile -Value '' -Encoding UTF8 }
    $more.VICTORY_KEYS_FILE = $keysFile
    if ($AutoEnter) { $more.VICTORY_KEYS = '18:Enter,23:Enter,28:Enter,33:Enter' }
    if (!$KeepTitleWatchdog) { $more.VICTORY_NO_WATCHDOG = '1' }
    else { Remove-Item Env:VICTORY_NO_WATCHDOG -ErrorAction SilentlyContinue }
    # Warm with the same translation controls as the game, including the
    # mesh payload ABI; warming with only EARLY_DEPTH gives another cache key.
    foreach ($key in $more.Keys) { Set-Item "Env:$key" $more[$key] }
    if ($Preload) {
        $preloadArgs = @('preload', $env:VICTORY_GAME_DIR, '--jobs', "$PipelineWorkers")
        switch ($PreloadMode) {
            'used' { $preloadArgs += '--used' }
            'shaders' { $preloadArgs += '--shaders-only' }
            'pipelines' { $preloadArgs += @('--pipelines-only', '--used') }
        }
        $preloadLog = Join-Path $PSScriptRoot ('diagnostics\preload-{0:yyyyMMdd-HHmmss}.log' -f (Get-Date))
        Write-Host "Preload mode=$PreloadMode workers=$PipelineWorkers; log: $preloadLog"
        $preloadWriter = [IO.StreamWriter]::new($preloadLog, $false, [Text.UTF8Encoding]::new($false))
        $preloadWriter.AutoFlush = $true
        $preloadErrors = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & $exe @preloadArgs 2>&1 | ForEach-Object { $line = "$_"; $preloadWriter.WriteLine($line); $line }
            $preloadExit = $LASTEXITCODE
        } finally { $ErrorActionPreference = $preloadErrors; $preloadWriter.Dispose() }
        if ($preloadExit -ne 0) { throw "Preload failed (exit $preloadExit). Log: $preloadLog" }
    }
    if ($WarmUsedPipelines -and (!$Preload -or $PreloadMode -eq 'shaders')) {
        $env:VICTORY_PIPELINE_WORKERS = "$PipelineWorkers"
        $beforeWarmErrors = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & $exe warm --used --jobs $PipelineWorkers
            $warmExit = $LASTEXITCODE
        } finally { $ErrorActionPreference = $beforeWarmErrors }
        if ($warmExit -ne 0) { throw "NVIDIA warm-up failed (exit $warmExit)." }
    }
    if ($PrepareOnly) { return }
    Write-Host 'NVIDIA + FSR3 + fxceless + local performance/memory integration; separate cache and saved-game snapshot.'
    Write-Host "Upstream log: $env:LOCALAPPDATA\victory\logs"
    $launch = @{
        Exe = (Join-Path $env:VICTORY_GAME_DIR 'game_scarlett_master.exe')
        Build = $build
        Dlss = $Dlss
        FgType = $FgType
        Preload = $false
        More = $more
    }
    if (!$SeriesX) { $launch.SeriesS = $true }
    if ($FrameGen) { $launch.FrameGen = $true }
    elseif ($NoFrameGenReady) { $launch.NoFrameGenReady = $true }
    if ($RecordMemory) {
        $memoryScript = Join-Path $PSScriptRoot 'Watch-Victory-Memory.ps1'
        $memoryCsv = Join-Path $PSScriptRoot ('diagnostics\memory-{0:yyyyMMdd-HHmmss}.csv' -f (Get-Date))
        if (!(Test-Path -LiteralPath $memoryScript)) { throw "Missing memory recorder: $memoryScript" }
        $memoryJob = Start-Job -FilePath $memoryScript -ArgumentList @(2, $memoryCsv)
        Write-Host "Memory CSV: $memoryCsv"
    }
    # Call the typed script directly: the untyped @args relay loses switch
    # binding and can pass True positionally as Build on Windows PowerShell.
    & (Join-Path $repo 'scripts\play-foxhound.ps1') @launch
} finally {
    if ($null -ne $memoryJob) {
        Stop-Job -Job $memoryJob -ErrorAction SilentlyContinue
        Receive-Job -Job $memoryJob -ErrorAction SilentlyContinue | Out-Host
        Remove-Job -Job $memoryJob -Force -ErrorAction SilentlyContinue
    }
    Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item "Env:$($_.Name)" }
    foreach ($key in $saved.Keys) { Set-Item "Env:$key" $saved[$key] }
}
