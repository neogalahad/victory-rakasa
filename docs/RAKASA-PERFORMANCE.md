# Measurement record — 2026-11-27

One test system: Windows 11, RTX 2060 SUPER (8 GB), about 16 GB system RAM, SATA SSD for assets and an NVMe system drive. CPU model was not captured reliably in the retained summary, so no model is asserted.

| Run | Scene samples | Median FPS | CPU preparation | GPU/wait section | Copy back |
|---|---:|---:|---:|---:|---:|
| 05:38–05:45 local, earlier integration | 55 | 8.80 | 41.30 ms | 59.60 ms | 10.40 ms |
| 06:11–06:16 local, pre-latest-package | 40 | 8.95 | 42.65 ms | 58.90 ms | 10.10 ms |
| Latest lean-patch/helper-priority package | — | **Not measured** | — | — | — |

Scene samples are periodic log windows with >=1000 draws/frame, not per-frame percentiles. The runs contain different scenes and are **not a controlled A/B comparison**. The final open-world window in the second run was 9.9 FPS, 33.8 ms preparation and 58.6 ms in the GPU/wait section. These sections are host telemetry, not a complete timestamp breakdown of every GPU pass. Thread/subsystem totals overlap and must not simply be summed.

The tester also reported 17–18 FPS in earlier warmed indoor/prologue sections and completing the prologue without a crash in those sessions. Those are observations, not independently reproduced benchmarks. The second recorded run ended by normal window close; five minutes without a crash is not a long stability test.

## Memory and storage, second run

Thirty samples, including startup. Process private commit peaked at 21,249 MiB; this is **not resident physical RAM**. Available system RAM dropped to 206 MiB. Sampled dedicated GPU usage peaked at 6,950 MiB and shared GPU usage at 5,591 MiB. GPU and disk counters can include other processes, so they are not a per-resource allocation census.

Asset disk reads: median 1.21 MiB/s, peak 371.01; queue median 0, peak 23. Short I/O spikes exist, but these figures do not establish SATA as the main sustained FPS bottleneck. The GPU was also idle behind CPU preparation for about 30 ms/frame in the last section.

An aggregate, path-free summary is in [the benchmark JSON](../benchmarks/rtx2060super-20261127.json). Raw game logs, memory addresses, screenshots and extracted data are not published.

## Offline preparation and validation

The local book knew 83,610 pipelines. **Only the 2,902 encountered/used pipelines were processed**, in 304 seconds on two workers; two had no host pipeline and no worker process crashed. This is not a claim that all 83,610 PSOs are ready, nor that these caches are portable.

Latest package: 371 GPU unit/integration tests passed, 0 failed, 38 ignored. A separate real-device test resolved four timestamp pairs across two command lists without DRED. Two formerly refused one-wave compute programs validate and create PSOs; the 128-thread relocation and 1024-thread Wave64 programs remain unsupported. Creating a PSO is not proof of its rendered output.

Actual game FPS, graphics and long-session stability of the latest package remain to be measured. The goal is 30 FPS; the published evidence does not claim that goal has been reached.
