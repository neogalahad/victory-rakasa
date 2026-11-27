# Tested 8 GB preset

This is the RTX 2060 SUPER / 16 GB RAM Series S preset. It is not an 8 GB global VRAM limiter. Shared GPU memory remains in use. Changing these values can reintroduce missing textures or device loss.

| Setting | Launcher default / measured configuration | Meaning |
|---|---|---|
| Console | Series S | Series X is not the benchmark profile |
| Upscaler | Profile by default; **DLSS for measured runs** | Profile uses the title's path; DLSS needs the optional build and DLL |
| Profile/DLSS render scale | 2/3 | Fixed 1280x720 -> 1920x1080 |
| Texture pool block | 16 MiB | Allocation granularity, not the whole memory budget |
| Local buffer copies | 1024 MiB, minimum 1024 KiB | One resource-class allowance, not all VRAM |
| Render-target reserve | 1024 MiB | Avoid allocating every spare byte to streaming textures |
| Texture top-mip drop | 1 | Experimental reduction for eligible sampled textures; writable resources preserve their required representation |
| Previous shown texture | 0 | Do not hold an old texture in a rewritten descriptor slot |
| Shadow window | 4096 KiB | Sized buffer view copy grid |
| GPU-upload window allowance | 1536 MiB | Capability/budget gated; falls back on unsupported hardware |
| Recording threads | 6 | Does not mean every game thread uses six cores |
| Deferred recording | 0 | The tested configuration |
| Pipeline workers | 2 | Limits compilation concurrency and memory peaks |
| Pipeline compute wait | 1 | Do not silently drop a pending compute pipeline |
| Relay / relay copy | 2 / 1 | Separate readback queue with lifetime protection |
| Data integrity / fetch check | 1 / 1 | Recheck stale fetches before landing them |
| Picked writes / scan | 2 / 8 MiB per frame | Return discovered GPU writes to title memory |
| Page-write notifications | all | Notify mapped/streamed texture paths |
| Masked patch / lean patch | 1 / 1 | Exact byte masks; dense tiny copy runs become patches |
| Mesh launch | 1 | Selected direct and single-record indirect mesh paths |
| Helper priority | 1 | Above-normal helper threads, not realtime process priority |
| Raw view clamp | 1 | Bounds-safe raw buffer views |

Idle snapshot reuse has a hard 32–512 MiB adaptive budget (one eighth of available headroom). Lean patch scratch reuse is capped at four buffers, each <=16 MiB and <=64 MiB in total. Active GPU readers retain their resources until the relevant fence; these limits do not free live data underneath them.

## Game-side settings used locally

The local generated settings were changed to motionBlur=false, motionBlurScale=0, grassLod=0.5, lodScale=0.75, rtDynamicShadows=false, shadowParticle=false, waterReflectionSSR=false, reflection dimensions 256x128, decorationResolutionShift=2, and UI 1920x1080. These are a record of requested settings, **not proof that every field is consumed by this build**. The last user report found little visible performance change. No game settings XML is distributed or silently overwritten by this launcher. The complete ray-tracing system was not proven disabled by those fields.

Do not copy another GPU's driver cache and expect it to work. Keep caches and saves outside the repository. A larger pagefile is not a replacement for dedicated VRAM; shared-memory use and paging can still be expensive.
