# Local performance integration

This checkout of trustno1-coder/VIctory-NVIDIA at d12eb1b2 includes the local Rakasa memory, texture, transfer and mesh-launch changes. NVIDIA Streamline and the F1/F3 menu are retained. No game files are included and no in-game FPS gain is claimed.

Use `E:\GTA6\Run-Victory-NVIDIA.ps1 -WarmUsedPipelines`. `-PrepareOnly` warms without launching the title. The launcher uses separate cache/save data and forwards F1 restarts through the same memory preset.

Validation: 951 library tests passed, 49 ignored; additional physical-GPU tiled-resource and amplification tests passed. Detailed results, settings, source snapshot and executable hashes are in `E:\GTA6\diagnostics\NVIDIA-LOCAL-INTEGRATION-2026-11-27.md` and its companion `nvidia-local-port-20261127` folder. Game stability and FPS remain unmeasured.

## FSR3 / fxceless follow-up (27 Kasım)
FSR3 2X + resmi FidelityFX2.4.0 signed runtime entegre edildi. Fxceless3e573d25/f299fba1 GPU/shader değişiklikleri,128MiB yapılandırılabilir RT fault havuzu,descriptor gate/dynamic wait ve wave32/walker düzeltmeleri alındı. FG texture bütçesi kullanılabilir swapchain'e göre seçilir. Ayrıntılar ve ölçüm sınırları: E:\GTA6\diagnostics\FSR-FXCELESS-INTEGRATION-2026-11-27.md. Oyun içi FPS kazancı ölçülmedi. Kaynak/EXE yedeği ve ayrı patch mevcut; commit/push yok.

## NVIDIA snapshot

Build with `cargo build --release -p victory`. The local launcher templates in
`scripts` expect to be copied to the parent project layout, with the game in
`gta6` and this checkout in `tools/victory-nvidia-test`. Create a `diagnostics`
directory beside the launchers for memory logs. The launcher also expects
separately installed DXC, Streamline and FidelityFX runtimes for the options
that use them.

This snapshot includes the 16 GiB host memory preset, bounded GPU memory
reclamation, merged GPU copies, persistent sampler ordering, Series S DLSS
menu mapping, and FSR 3 frame generation. The local launcher enables the
existing USB/Bluetooth DualSense backend. Local graphics XML and menu saves
are installation data and are kept separately.

The last integration recorded 554 GPU and 23 application tests passing.
A later local gameplay run reported 9.7 median rendered FPS in samples with
at least 2,000 draws per frame on RTX 2060 SUPER. FSR presentation was active.
Scenes differ across runs and this is not a controlled performance comparison.
