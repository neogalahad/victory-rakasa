# Changes, provenance and credits

## Base and authorship

Base snapshot: `f4b48ad766ddbec1a1867022cd42f7645b0dd55e` (cool_fox pareto-residency). It is an ancestor of DoubleGhosty/cool_fox. This fork's branch is based on that known working snapshot; it is **not a claim that all current upstream commits have been merged**. Upstream Git history, licence notices and source headers are retained.

The broader lineage includes [VIctory](https://github.com/Marvisak/VIctory), [cool_fox](https://github.com/DoubleGhosty/cool_fox), [fxceless](https://github.com/fxceless/victory-gta6), [AvatarManz](https://github.com/avatarmanz/VIctory-7900XTX), [Belobug](https://github.com/Belobug/VIctory-Belobug-AMD), [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) and XCL research. Their work is not presented as independently invented by this fork. Not every repository reviewed contributed code to the final snapshot.

## Selected ports and local adaptations

- fxceless `81d54b06`: saturating the large buffer compare's first slice at the copy start, with a local large-buffer regression.
- fxceless `3221ac42`: exact byte-masked GPU patches adapted to local flight/merge ownership.
- fxceless `50c79c35`: dense pages patched before the tiny-copy cap, rehash spans per piece, and scratch reuse. Local version preserves the parallel atomic copy budget and adds a <=64 MiB pool cap.
- fxceless `b1d777a8`, selected mesh-launch portions: amplification launch for selected mesh dispatch paths, retaining the plain fallback; not the whole upstream changeset.
- NVIDIA fork `63957271` / associated DLSS integration: optional DLSS SR and FidelityFX dispatch interop adapted to Series S, retained resource lifetimes and separate builds. No frame-generation integration is claimed.
- NVIDIA `80c70b71`: helper-thread scheduling priority.
- NVIDIA `aec85efb`: raw-view bounds and regression tests.
- Earlier NVIDIA render-scale hooks validate executable identity and original bytes before modifying a loaded image; the on-disk executable is not rewritten.
- Earlier BCPack dictionary/index fixes, BC7 rotation handling, shader integer/sign-extension corrections and texture ordering/lifetime changes were retained from the ongoing local integration. Existing source and upstream commit history provide their attribution.

## Local integration work

- Consistent 16/32/64 MiB texture/upload pool sizing and pressure-aware allocation/admission; 16 MiB profile for the test PC.
- Fence-backed resource retirement, staging-flight protection, fetched-data checks, texture generation checks and stale descriptor protections.
- Small palette validity and guest-dimension-preserving top-mip reduction for eligible textures.
- Refresh-before-upload ordering and streaming/page-write notifications; fair retries during low-FPS loading.
- Cached CPU detile row patterns and run copies; game-side memory safety preserved.
- Exact descriptor range unions through the normal refresh-front batching path, preserving holes and serial updates per Shadow. Legacy fallback paths may still use enclosing ranges.
- Hard, adaptive idle snapshot budget; no oversized first allocation bypass.
- Identity-indexed dirty/whole/patch lookup instead of repeated linear searches during submission preparation.
- Timestamp instrumentation for internal patch/audit, upload, rehash and compare phases, plus DLSS. Timing works without DRED and identifies timestamp-capacity tails instead of blaming the last shader.
- Portable 8 GB launcher, process/memory logging and executable/settings metadata, with external cache/data paths.

## Known limitations / work not claimed

30 FPS, all assets fitting dedicated 8 GB, universally correct lighting/textures, broad hardware compatibility, native standalone porting and frame generation are **not completed features**. Unsupported multi-wave programs remain. GPU detile, direct constants-heap sharing, new paired-lane/RT structure-builder code and other renderer-port experiments were reviewed but not wholesale enabled. Colour filters that merely suppress purple pixels were not adopted as a correctness fix.

This is a GPL-3.0-or-later compatibility-layer fork, subject to the existing BCPack-table exception documented by upstream. NVIDIA SDK components are obtained separately under their own licence. Preserve these notices in redistributions.
