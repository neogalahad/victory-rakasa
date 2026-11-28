//! Host pipelines are made by workers, not by the title thread that first
//! records a draw with them. Translating a shader and the host driver's
//! compile take from milliseconds to seconds each (structurisation of the
//! biggest compute programs ~0.4 s, some driver compiles 3.4 s), and
//! the title's first world frame wants over 1,200 new pipelines: made
//! on its recording threads, that frame took more than 30 s and the
//! title's GPU watchdog ended the run (decision 0007, "Pipelines made off
//! the title's threads").
//!
//! A first use queues the pipeline and waits for it within a budget per
//! frame, so the cheap ones (menus, one-off passes such as a colour-grading
//! bake) are there at once as before; past the budget a draw or dispatch
//! whose pipeline is not ready is dropped, as an untranslated one is.
//!
//! The default budget is half a second per title frame. A pass the title
//! runs only once and whose pipeline takes longer is lost. Passes over the
//! screen (no vertex input, no depth) have workers and a longer budget of
//! their own ([`screen_budget`]): the title fills its lighting tables with
//! such draws once, at the world's first frame, and behind a world's worth of
//! pipelines they were dropped; that run had no lamps and no diffuse light to
//! its end (run textures-d2, the first after a new translation; Belobug
//! 18e57db8 found the same).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::host::{GraphicsState, HostPipeline};

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Box<GraphicsState>>,
    queue_state: AtomicU8,
    /// Taken by a worker from [`Queue::slow`].
    was_slow: AtomicBool,
    /// Taken by a worker from the resolves' own line ([`Queue::resolves`]).
    as_resolve: AtomicBool,
    made: OnceLock<Option<HostPipeline>>,
    /// What identifies it across runs (shader containers and state), and
    /// whether a draw or dispatch has requested it yet.
    key: String,
    used: AtomicBool,
    /// A pass over the screen ([`GraphicsState::screen_pass`]) or a confirmed
    /// opening-scene / bake producer that must never sit behind cold RT shaders.
    screen: bool,
    /// Confirmed first-scene / bake producer prepared early even on a cold cache.
    scene_input: bool,
    ped_skinning_warmup: Option<bool>,
    /// Why this pipeline is intentionally skipped (e.g. RT resolve without BVH).
    left_out: Option<&'static str>,
    /// A per-material ray-tracing resolve (`*:CS_RaytracingResolve`): while it
    /// is being made its dispatches are dropped at once, never waited for.
    /// There are about a thousand of these programs and the card's driver
    /// takes seconds for one. Run 403 (ray tracing on): for the 3 minutes some
    /// were being made, the threads that translate the title's lists slept the
    /// frame's wait budget on them and dropped the dispatch anyway: 279 ms a
    /// frame (20 readings) against 54 ms (5 readings) once none was being
    /// made, at the same 3,000-4,000 draws.
    no_wait: bool,
}

/// Dispatches dropped because their resolve was still being made
/// ([`Pending::no_wait`]), since the start.
static NOT_WAITED: AtomicU64 = AtomicU64::new(0);

fn named(shaders: &[Arc<Shader>], name: &[u8]) -> bool {
    shaders
        .iter()
        .any(|s| s.stage == "compute" && s.container.windows(name.len()).any(|w| w == name))
}

/// Shader hashes whose pipelines are left out in every build
/// (`VICTORY_LEAVE_OUT=<16 hex digits>[,..]`; `VICTORY_SKIP_PIPELINES` does
/// the same in diagnostics builds only). The decal heap's
/// `CS_DefragHeap_ComputeRelocations` (02384a60fda6f2d0), translatable for
/// 32-lane hosts through host waves that meet by spinning, took 11.85 ms of
/// the card a frame in the first gameplay area (timing run, 2026-11-26).
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        std::env::var("VICTORY_LEAVE_OUT")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .collect()
    })
}

/// The light in the water's volume, in tiles (`water_shading:CS_TransmissionVolumetrics_Tiled`
/// and `_Tiled_LocalLights`, the title 1.0.2.1): programs of one 64-lane wave a group, which a
/// host of 32-lane waves gets in the wave-wide form only (`victory_shader::emit`, 4 and 7
/// branches taken wave-wide). In that form they leave whole tiles of open water dark, around
/// boats, along shores and under bridges, and take about 15 ms of the card a frame (RTX 5070,
/// runs r_water1 and r_water3 of 2026-11-26: 25 fps with them, 30 without, the blocks gone;
/// fxceless/victory-fork's README of 2026-11-27 names the same two programs and form). Left
/// out there, the water has no light of its own depth (darker, bluer) and no blocks;
/// `VICTORY_WATER_LIGHT=1` runs them as before.
const WATER_LIGHT: [&str; 2] = ["5dc3b25986622949", "6f225b641c5b0708"];

fn water_light_left_out(shaders: &[Arc<Shader>]) -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    !*ASKED.get_or_init(|| std::env::var_os("VICTORY_WATER_LIGHT").is_some_and(|v| v == "1"))
        && victory_shader::emit::host_settings()[0] == 32
        && shaders.iter().any(|s| WATER_LIGHT.contains(&s.hash.as_str()))
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in VICTORY_LEAVE_OUT, left out");
    }
    if water_light_left_out(shaders) {
        return Some("the water's tiled light on a host of 32-lane waves (dark blocks; VICTORY_WATER_LIGHT=1 runs it), left out");
    }
    static SKIP_RT_RESOLVE: OnceLock<bool> = OnceLock::new();
    let skip_rt = *SKIP_RT_RESOLVE.get_or_init(|| {
        let builder = std::env::var_os("VICTORY_BVH_BUILDER").is_some_and(|v| v == "1");
        if builder {
            return false;
        }
        // Without BVH, ~1,000 CS_RaytracingResolve shaders shade no hits while
        // clogging the cold compiler queue; skip unless VICTORY_RT_RESOLVE=1.
        std::env::var_os("VICTORY_RT_RESOLVE").is_none_or(|v| v == "0")
    });
    if skip_rt && named(shaders, b"CS_RaytracingResolve") {
        return Some("shades ray-tracing hits without BVH, left out");
    }
    static SKIP_ACTIVATE_RAYS: OnceLock<bool> = OnceLock::new();
    let skip_activate = *SKIP_ACTIVATE_RAYS.get_or_init(|| std::env::var_os("VICTORY_ACTIVATE_RAYS").is_some_and(|v| v == "0"));
    if skip_activate && named(shaders, b"CS_ScreenProbes_ActivateRays") {
        return Some("ray activation shader without BVH, left out");
    }
    None
}

/// Confirmed first-scene producers. Prepare these at creation even on a cold
/// launch so cutscene lighting, tiling, and bakes never miss their first frame.
fn scene_input(shaders: &[Arc<Shader>]) -> bool {
    shaders.iter().any(|s| {
        matches!(
            s.hash.as_str(),
            "970c4fbb3b017c0e"
                | "068c90badc86f1fd"
                | "e4a7e088c7780ce8"
                | "ebe4e53f031f5249"
                | "2cc4c197ee29e291"
                | "369cbe906ea72764"
        ) || crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str())
    })
}

fn early_scene_passes() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("VICTORY_EARLY_SCENE_PASSES").is_none_or(|v| v != "0"))
}

/// Select work from its declared entry point once per interned shader.
pub(super) fn background_shader(stage: &str, bytes: &[u8]) -> bool {
    let entry = || victory_shader::Container::parse(bytes).ok().and_then(|c| c.entry_function_name());
    match stage {
        // The 64 regular weathering permutations were created four minutes
        // before one burst of first use. The special-feature companions differ.
        "pixel" => {
            static ENABLED: OnceLock<bool> = OnceLock::new();
            *ENABLED.get_or_init(|| std::env::var_os("VICTORY_EARLY_WEATHERING").is_none_or(|v| v != "0"))
                && entry().is_some_and(|name| name.starts_with("PS_TiledWeathering_WEATHERING_TILETYPE_ID_"))
        }
        // Eight binaries share this exact constraint-solver entry. Six were
        // used across the matched cold and warm captures; two waited over
        // 400 ms in run 194620.
        "compute" => early_scene_passes() && entry() == Some("CS_SolvePerVertConstraint_de9d2ad2_Wrapped"),
        _ => false,
    }
}

/// Title 1.0.2.1 opening character pipeline keys (compute shader hashes).
/// Both cold runs prepared the original three but showed missing heads.
/// In particular the standard variants, blendshape velocities, and second
/// LOD output first bound seconds before compilation finished, while the
/// full-cache replay had the head. The general workers can start these as
/// they are created during loading, without waiting on a dispatch.
const CHARACTER_COMPUTE: &[&str] = &[
    // CS_PedStandardSkinning_0 through _11. _9 already uses the screen
    // worker policy in scene_input and keeps that policy under either arm.
    "3a79195f06d3ed85", "12eae112b559091c", "2bba29bbd7c019bc", "a1d865bdfb3559eb",
    "9e574a1f1ca33f54", "24f989b98dcb03f0", "a97f7e8b86eb064f", "fb332f777bae57fb",
    "512416d975ace48b", "af2fa61072fabb44", "36e010b53acffd77",
    "53af89c0e1dccd2a", // CS_PosOnlyLodSkinning
    "c0105b973dae7e43", // CS_PosOnlyLodSkinningSecmo
    "61e54e90adccaf6a", // CS_ComputeBlendshapeMappings
    "90a0692af4320129", // CSComputeSkinningPedBlendShapesVelocity
    "82a2ad6d07417d36", // CSComputeSkinningPedBlendShapesSecMotionVelocity
    "dd24ff46af3ae6ee", // CSComputeSkinningPedVelocity
    "904e7a51e3fab26c", // CSComputeSkinningPedSecMotionVelocity
    "e06a21f3cea46973", // CSComputeSkinningSlodPed
    "3cf39f4495b908d0", // CSComputeSkinningDefaultVelocity
    "4518151afe8c6c09", // CSComputeSkinningSecMotionVelocity
    "9f017d9011377efa", // CS_BatchCullPreSkinnedMeshlets
    "0452fc2d2e2fc4c3", // CS_BatchCullPreSkinnedMeshlets_Prev
];

/// Explicit 0 retains the demand-only control and first-request measurements.
fn ped_skinning_warmup(shaders: &[Arc<Shader>]) -> Option<bool> {
    let [shader] = shaders else { return None };
    if shader.stage != "compute" || !CHARACTER_COMPUTE.contains(&shader.hash.as_str()) {
        return None;
    }
    static ENABLED: OnceLock<bool> = OnceLock::new();
    Some(*ENABLED.get_or_init(|| std::env::var_os("VICTORY_EARLY_PED_SKINNING").is_none_or(|v| v != "0")))
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Box<GraphicsState>>) -> Pending {
        let mut key = blake3::Hasher::new();
        for s in &shaders {
            key.update(s.stage.as_bytes());
            key.update(s.hash.as_bytes());
        }
        key.update(graphics.as_ref().map(|g| g.describe()).unwrap_or_default().as_bytes());
        let ped_skinning_warmup = ped_skinning_warmup(&shaders);
        let scene_input = scene_input(&shaders);
        let screen = (graphics.as_ref().is_some_and(|g| g.screen_pass())
            && shaders.iter().all(|s| s.stage != "mesh"))
            || scene_input;
        let left_out = left_out(&shaders);
        let no_wait = named(&shaders, b"CS_RaytracingResolve");
        Pending {
            screen,
            scene_input,
            ped_skinning_warmup,
            left_out,
            no_wait,
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            was_slow: AtomicBool::new(false),
            as_resolve: AtomicBool::new(false),
            made: OnceLock::new(),
            key: key.finalize().to_hex()[..32].to_owned(),
            used: AtomicBool::new(false),
        }
    }

    fn background_pass(&self) -> bool {
        match self.shaders.as_slice() {
            [vs, ps] if vs.stage == "vertex" => ps.background_shader,
            [cs] if cs.stage == "compute" => cs.background_shader,
            [ms, ps] if ms.stage == "mesh" && ps.stage == "pixel" => {
                // The similarly named alpha materials span 118 full states.
                // Limit lookahead to exact states with repeated cold delays
                // and a directly timed wait in run 194620.
                if matches!(self.key.as_str(),
                    "a970306fe5f75ef8a1369e4991e7d065"
                    | "a35f26ef6ab0d21a82b8a2e03a8a9fc2"
                    | "14fe98f74559cdc392a85e195b3682f6"
                    | "6278c61172dbb364c62c2a6f4b4b3f77" // instanced alpha clip
                ) {
                    return early_scene_passes();
                }
                // Two 500 ms first-use timeouts in run 191338. The alpha
                // transmission state also timed out in 190306. The deferred
                // pair has two states differing only in the stencil write mask;
                // its last saved list predates the request, so prepare both.
                static ENABLED: OnceLock<bool> = OnceLock::new();
                matches!(self.key.as_str(),
                    "f84ebae801a64b46bedcb5a8b520f8e8" // PS_PedAlphaTransmission
                    | "0094aaa5f93ab77a4530978fc6193664" // PS_DeferredPedTexturedNC, mask ff
                    | "7db39ad51d3f5708dfaddfd55aacc030" // same shader pair, mask 4f
                ) && *ENABLED.get_or_init(|| {
                    std::env::var_os("VICTORY_EARLY_PED_MATERIALS").is_none_or(|v| v != "0")
                })
            }
            _ => false,
        }
    }

    fn creation_priority(&self) -> Option<u8> {
        if self.left_out.is_some() || self.shaders.is_empty() {
            None
        } else if self.scene_input || self.ped_skinning_warmup == Some(true) {
            Some(REQUESTED)
        } else {
            (self.background_pass() || super::library::wanted_early(&self.key)).then_some(EARLY)
        }
    }

    pub(super) fn key(&self) -> &str {
        &self.key
    }

    fn make(&self) {
        self.made.get_or_init(|| {
            let began = Instant::now();
            let made = HostPipeline::new(&self.shaders, self.graphics.as_deref());
            super::library::note_time(&self.key, began.elapsed().as_millis() as u64);
            made
        });
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
}

/// Why a pipeline has no host pipeline (diagnostics): left out on purpose
/// ([`left_out`]), its shaders that do not translate, else "refused" or
/// "being made"; `None` if it has one. (A pipeline left out is never made:
/// it was counted as "being made" in every frame, some 630 indirect
/// ray-tracing resolves a frame in gameplay, while no pipeline was queued.)
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    if let Some(why) = p.left_out {
        return Some(format!("left out on purpose: {why}"));
    }
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

/// The hashes of the shaders `p` is made of.
pub(crate) fn hashes(p: &Pending) -> String {
    let hashes: Vec<&str> = p.shaders.iter().map(|s| s.hash.as_str()).collect();
    hashes.join("+")
}

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Waiting allowed per title frame, over all threads.
fn wait_budget() -> Duration {
    static BUDGET: OnceLock<Duration> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let millis = std::env::var("VICTORY_PIPELINE_WAIT_MS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(500);
        tracing::info!(millis, "host pipeline wait budget per frame");
        Duration::from_millis(millis)
    })
}

/// As [`wait_budget`], for passes over the screen (`VICTORY_SCREEN_WAIT_MS`,
/// 10 s; 0: like the others). Below the title's 30 s watchdog.
fn screen_budget() -> Duration {
    static BUDGET: OnceLock<Duration> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let millis = std::env::var("VICTORY_SCREEN_WAIT_MS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(10_000);
        Duration::from_millis(millis)
    })
}

/// Whether passes over the screen go before the others.
fn screens_first() -> bool {
    !screen_budget().is_zero()
}

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Draws and dispatches (direct and indirect) asked of a pipeline left out on
/// purpose ([`left_out`]), since the last [`take_left_out`].
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// See [`LEFT_OUT`] (for the frame line).
pub(crate) fn take_left_out() -> u64 {
    LEFT_OUT.swap(0, Ordering::Relaxed)
}

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if p.left_out.is_some() {
        LEFT_OUT.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    // A still-pending pipeline was requested by the title too. Prewarm it
    // on the next launch, even if this run never got to use it.
    if !p.used.load(Ordering::Relaxed) && !p.used.swap(true, Ordering::Relaxed) {
        super::library::note_used(&p.key);
    }
    if p.made.get().is_none() {
        start(p, REQUESTED);
        if p.no_wait {
            let n = NOT_WAITED.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_power_of_two() {
                tracing::info!(
                    n,
                    being_made = WAITING.load(Ordering::Relaxed),
                    "ray-tracing resolves dropped while their pipeline is being made, not waited for"
                );
            }
        } else if p.graphics.is_none() && compute_waits() {
            p.make();

        } else {
            wait(p, crate::frame::current());
        }
    }
    p.made.get()?.as_ref()
}

fn compute_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIPELINE_COMPUTE_WAIT").is_none_or(|v| v != "0"))
}

/// Makes `p` on this thread if it is not made yet (waiting for a worker
/// that is making it); whether it has a host pipeline.
pub(crate) fn now(p: &Arc<Pending>) -> bool {
    if p.left_out.is_some() {
        return false;
    }
    p.make();
    p.made.get().is_some_and(|made| made.is_some())
}

/// At the title's creation of a pipeline: starts it at once if an earlier
/// run drew with it (during loading, so the world's first frames find it),
/// or if it is a confirmed opening-scene / bake producer.
pub(crate) fn early(p: &Arc<Pending>) {
    if let Some(priority) = p.creation_priority() {
        // If a worker could not start, leave this speculative compile for
        // normal first use instead of doing it on the title's loading thread.
        if (p.ped_skinning_warmup == Some(true) || p.background_pass()) && !workers() {
            return;
        }
        super::library::EARLY.fetch_add(1, Ordering::Relaxed);
        start(p, priority);
    }
}

/// Whether the frame's budget is one for all threads together: a thread
/// that waits takes what is left of it and gives back what it did not
/// use. Counted only when a wait had ended, the budget was one per thread:
/// each of the title's five recording threads began its first wait of a
/// frame with nothing counted yet and waited the whole half second, 2.5 s
/// of waiting in every frame in which pipelines were being made (runs
/// 34-49: "2504 ms waiting for pipelines" in each such frame).
/// On by default; `VICTORY_PIPELINE_WAIT_SHARED=0` counts as before.
fn shared_budget() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIPELINE_WAIT_SHARED").is_none_or(|v| v != "0"))
}

/// Waits for `p` while frame `frame` has budget left.
fn wait(p: &Pending, frame: u64) {
    let screen = p.screen && screens_first();
    let budget = if screen { screen_budget() } else { wait_budget() };
    if budget.is_zero() {
        return;
    }
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now); of the passes over the screen too.
    static SPENT: [Mutex<(u64, Duration)>; 2] = [const { Mutex::new((u64::MAX, Duration::ZERO)) }; 2];
    let spent_of = &SPENT[usize::from(screen)];
    let shared = shared_budget();
    let left = {
        let mut spent = spent_of.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = budget.saturating_sub(spent.1);
        if shared {
            spent.1 += left;
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while p.made.get().is_none() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        held = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner()).0;
    }
    drop(held);
    let elapsed = started.elapsed();
    let waited = elapsed.min(left);
    if waited >= Duration::from_millis(50) {
        // Which pipeline a frame's wait went on, in every build.
        static LONG: AtomicU64 = AtomicU64::new(0);
        static LONG_MS: AtomicU64 = AtomicU64::new(0);
        let ms = waited.as_millis() as u64;
        let all_ms = LONG_MS.fetch_add(ms, Ordering::Relaxed) + ms;
        let n = LONG.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() || n.is_multiple_of(64) {
            tracing::info!(
                n,
                all_ms,
                ms,
                made = p.made.get().is_some(),
                being_made = WAITING.load(Ordering::Relaxed),
                shaders = ?p.shaders,
                "a host pipeline was waited for 50 ms or more"
            );
        }
    }
    if screen && waited > Duration::from_millis(500) {
        tracing::info!(
            ms = waited.as_millis() as u64,
            made = p.made.get().is_some(),
            shaders = ?p.shaders,
            "a pass over the screen was waited for (VICTORY_SCREEN_WAIT_MS=0: dropped past half a second a frame)"
        );
    }
    {
        let mut spent = spent_of.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == frame {
            if shared {
                spent.1 = spent.1.saturating_sub(left - waited);
            } else {
                spent.1 += waited;
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(
        crate::copystat::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
}

const NOT_QUEUED: u8 = 0;
const EARLY: u8 = 1;
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How many workers may make pipelines at once that are known to take long
/// and that no draw has asked for: a quarter of them. On a fresh cache (a
/// change of the translator or the driver) the early list begins with
/// programs that take tens of seconds each: all 16 workers were in them
/// through the whole of the title's loading, 97 pipelines made in 20 s, and
/// the first minute and a half of the world ran at 0.5 to 1.6 s a frame,
/// dropping up to 2,900 draws a frame (run shaders-1).
/// `VICTORY_PIPELINE_SLOW=0`: in the order the title creates them, as before.
fn slow_limit() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        if std::env::var_os("VICTORY_PIPELINE_SLOW").is_some_and(|v| v == "0") {
            usize::MAX
        } else {
            (worker_count(None, std::thread::available_parallelism().map_or(2, |n| n.get())) / 4).max(1)
        }
    })
}

/// How many workers may make ray-tracing resolves at once: all but a quarter
/// of them, which stay free for the pipelines draws ask for.
fn resolve_limit() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let workers = worker_count(None, std::thread::available_parallelism().map_or(2, |n| n.get()));
        (workers - workers / 4).max(1)
    })
}

struct Queue {
    /// Requested passes over the screen: before all others, and the only ones
    /// [`SCREEN_WORKERS`] take.
    screen: VecDeque<Arc<Pending>>,
    early: VecDeque<Arc<Pending>>,
    /// Those of the early ones known to take long, and how many of them are
    /// being made ([`slow_limit`]).
    slow: VecDeque<Arc<Pending>>,
    slow_now: usize,
    /// The opening character programs, FIFO ahead of other general
    /// work, without consuming the screen workers or their longer budget.
    skinning: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// Requested per-material ray-tracing resolves ([`Pending::no_wait`]), and
    /// how many are being made ([`resolve_limit`]). They are hundreds at once
    /// and take seconds each: in the one line of requested pipelines every
    /// other pipeline a draw asked for stood behind them, and the frame's wait
    /// budget went on that one each frame (run 405: 300 ms frames with the
    /// resolves not waited for, 90 to 530 draws a frame dropped).
    resolves: VecDeque<Arc<Pending>>,
    resolves_now: usize,
}

impl Queue {
    const fn new() -> Self {
        Self {
            screen: VecDeque::new(),
            early: VecDeque::new(),
            slow: VecDeque::new(),
            slow_now: 0,
            skinning: VecDeque::new(),
            requested: VecDeque::new(),
            resolves: VecDeque::new(),
            resolves_now: 0,
        }
    }

    /// Queues an unrequested pipeline or promotes one queued at creation.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        // Use capped background workers for the measured materials while
        // their compilation is still speculative. A draw
        // promotes it to the usual demand queue.
        let slow = priority == EARLY && slow_limit() != usize::MAX
            && (p.background_pass() || super::library::slow(&p.key));
        self.push_as(p, priority, slow)
    }

    fn push_as(&mut self, p: &Arc<Pending>, priority: u8, slow: bool) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED && p.screen && screens_first() {
            self.screen.push_back(p.clone());
        } else if priority == REQUESTED && p.no_wait {
            self.resolves.push_back(p.clone());
        } else if priority == REQUESTED && p.ped_skinning_warmup == Some(true) {
            self.skinning.push_back(p.clone());
        } else if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if slow {
            self.slow.push_back(p.clone());
        } else {
            self.early.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED)
    }

    fn pop(&mut self, screens_only: bool, slow_limit: usize) -> Option<Arc<Pending>> {
        // An early entry can have been promoted and claimed already.
        let unclaimed = |list: &mut VecDeque<Arc<Pending>>| {
            std::iter::from_fn(|| list.pop_front()).find(|p| p.queue_state.load(Ordering::Relaxed) == EARLY)
        };
        let mut p = self.screen.pop_front();
        if p.is_none() && !screens_only {
            p = self.skinning.pop_front().or_else(|| self.requested.pop_front());
            if p.is_none() && self.resolves_now < resolve_limit() {
                p = self.resolves.pop_front();
                if let Some(p) = &p {
                    p.as_resolve.store(true, Ordering::Relaxed);
                    self.resolves_now += 1;
                }
            }
            if p.is_none() {
                p = unclaimed(&mut self.early);
            }
            if p.is_none() && self.slow_now < slow_limit {
                p = unclaimed(&mut self.slow);
                if let Some(p) = &p {
                    p.was_slow.store(true, Ordering::Relaxed);
                    self.slow_now += 1;
                }
            }
        }
        let p = p?;
        p.queue_state.store(MAKING, Ordering::Relaxed);
        Some(p)
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Start or promote work for a draw without waiting behind the entire early
/// list. Queue changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    if p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            p.make();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        }
        // (One woken could be a worker that takes passes over the screen
        // alone: it would leave the pipeline to nobody.)
        AVAILABLE.notify_all();
    }
}

/// Workers that make passes over the screen alone, besides the others.
const SCREEN_WORKERS: usize = 2;

fn next(screens_only: bool) -> Arc<Pending> {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(p) = queue.pop(screens_only, slow_limit()) {
            return p;
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

/// How many workers make pipelines: `asked` (`VICTORY_PIPELINE_WORKERS`, 1 to
/// 64), else two thirds of the logical processors, 2 to 16. They run below the
/// title's own threads, and a cold cache queues hundreds at once.
fn worker_count(asked: Option<usize>, processors: usize) -> usize {
    worker_count_for(asked, processors, false)
}

fn worker_count_for(asked: Option<usize>, processors: usize, limited_ram: bool) -> usize {
    match asked {
        Some(n) => n.clamp(1, 64),
        None if limited_ram => (processors * 3 / 4).clamp(2, 8),
        None => (processors * 2 / 3).clamp(2, 16),
    }
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let workers = worker_count_for(
            std::env::var("VICTORY_PIPELINE_WORKERS")
                .ok()
                .and_then(|v| v.trim().parse().ok()),
            std::thread::available_parallelism().map_or(2, |n| n.get()),
            crate::residency::limited_host_ram(),
        );
        tracing::info!(workers, "pipeline workers");
        let screens = if screens_first() { SCREEN_WORKERS } else { 0 };
        for i in 0..workers + screens {
            let screens_only = i >= workers;
            let spawned = std::thread::Builder::new()
                .name(format!("victory-pipelines-{i}"))
                .spawn(move || {
                    // Below the title's own threads (loading, recording),
                    // and the streaming one, which is below normal itself
                    // (`VICTORY_PIPELINE_LOWEST=0`: level with it, as before).
                    let lowest = !screens_only && std::env::var_os("VICTORY_PIPELINE_LOWEST").is_none_or(|v| v != "0");
                    // SAFETY: a plain call on our own thread.
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let priority = if lowest { THREAD_PRIORITY_LOWEST } else { THREAD_PRIORITY_BELOW_NORMAL };
                        let _ = SetThreadPriority(GetCurrentThread(), priority);
                    }
                    loop {
                        let p = next(screens_only);
                        p.make();
                        if p.was_slow.load(Ordering::Relaxed) {
                            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                            queue.slow_now -= 1;
                            AVAILABLE.notify_all();
                        }
                        if p.as_resolve.load(Ordering::Relaxed) {
                            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                            queue.resolves_now -= 1;
                            AVAILABLE.notify_all();
                        }
                        if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
                            drained();
                        } else {
                            super::library::save(false);
                        }
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "no pipeline worker");
            } else {
                running = true;
            }
        }
        running
    })
}

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: logged after a batch of 10 or more, and
/// the cache saved (at most every 20 s).
fn drained() {
    use super::library::{EARLY, LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        tracing::info!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            started_early = EARLY.load(Ordering::Relaxed),
            "host pipelines all made"
        );
    }
    super::library::save(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipeline(stage: &'static str, hash: &str) -> Pending {
        Pending::new(
            vec![Arc::new(Shader {
                stage,
                hash: hash.to_owned(),
                container: Vec::new(),
                ambient: None,
                background_shader: false,
                translated: OnceLock::new(),
            })],
            None,
        )
    }

    #[test]
    fn background_shaders_use_the_declared_psv_entry_and_stage() {
        // PSV3 with one resource record and three names. The title container
        // has the same layout; no shader compiler or D3D device is needed.
        let plain = b"PS_TiledWeathering_WEATHERING_TILETYPE_ID_DEFAULT_22222222_Wrapped";
        let special = b"PS_TiledWeathering_SpecialFeaturesEnabled_WEATHERING_TILETYPE_ID_DEFAULT_11111111_Wrapped";
        let mut table = vec![0];
        table.extend_from_slice(special);
        table.push(0);
        let offset = table.len() as u32;
        table.extend_from_slice(plain);
        table.push(0);
        let solver_offset = table.len() as u32;
        table.extend_from_slice(b"CS_SolvePerVertConstraint_de9d2ad2_Wrapped\0");
        table.resize(table.len().next_multiple_of(4), 0);
        let mut psv = 52u32.to_le_bytes().to_vec();
        psv.resize(56, 0);
        psv[52..56].copy_from_slice(&offset.to_le_bytes());
        psv.extend_from_slice(&1u32.to_le_bytes());
        psv.extend_from_slice(&16u32.to_le_bytes());
        psv.extend_from_slice(&[0; 16]);
        psv.extend_from_slice(&(table.len() as u32).to_le_bytes());
        psv.extend_from_slice(&table);

        let mut bytes = vec![0u8; 36];
        bytes[..4].copy_from_slice(b"DXBC");
        bytes[24..28].copy_from_slice(&((44 + psv.len()) as u32).to_le_bytes());
        bytes[28..32].copy_from_slice(&1u32.to_le_bytes());
        bytes[32..36].copy_from_slice(&36u32.to_le_bytes());
        bytes.extend_from_slice(b"PSV0");
        bytes.extend_from_slice(&(psv.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&psv);
        let enabled = std::env::var_os("VICTORY_EARLY_WEATHERING").is_none_or(|v| v != "0");
        assert_eq!(background_shader("pixel", &bytes), enabled);
        assert!(!background_shader("compute", &bytes));
        bytes[96..100].copy_from_slice(&solver_offset.to_le_bytes());
        assert_eq!(background_shader("compute", &bytes), early_scene_passes());
        assert!(!background_shader("pixel", &bytes));
        bytes[96..100].copy_from_slice(&1u32.to_le_bytes());
        assert!(!background_shader("pixel", &bytes));
        bytes[96..100].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!background_shader("pixel", &bytes));
        assert!(!background_shader("pixel", &bytes[..bytes.len() - 1]));
    }

    #[test]
    fn ped_material_prewarm_uses_only_the_measured_mesh_states() {
        let enabled = std::env::var_os("VICTORY_EARLY_PED_MATERIALS").is_none_or(|v| v != "0");
        let ms = pipeline("mesh", "character-mesh").shaders.remove(0);
        let ps = pipeline("pixel", "character-pixel").shaders.remove(0);
        let mut material = Pending::new(vec![ms, ps], None);
        for key in [
            "f84ebae801a64b46bedcb5a8b520f8e8",
            "0094aaa5f93ab77a4530978fc6193664",
            "7db39ad51d3f5708dfaddfd55aacc030",
        ] {
            material.key = key.to_owned();
            assert_eq!(material.background_pass(), enabled);
            assert_eq!(material.creation_priority(), enabled.then_some(EARLY));
        }
        // Same alpha-transmission shaders with a different depth state.
        material.key = "09dcd86e30af1f10e42a97d301081da8".to_owned();
        assert!(!material.background_pass());
        assert_eq!(material.creation_priority(), None);
    }

    #[test]
    fn measured_scene_passes_use_background_priority() {
        let ms = pipeline("mesh", "scene-mesh").shaders.remove(0);
        let ps = pipeline("pixel", "scene-pixel").shaders.remove(0);
        let mut p = Pending::new(vec![ms, ps], None);
        for key in [
            "a970306fe5f75ef8a1369e4991e7d065",
            "a35f26ef6ab0d21a82b8a2e03a8a9fc2",
            "14fe98f74559cdc392a85e195b3682f6",
            "6278c61172dbb364c62c2a6f4b4b3f77",
        ] {
            p.key = key.to_owned();
            assert_eq!(p.creation_priority(), early_scene_passes().then_some(EARLY));
        }
        // Other graphics state for the same instanced alpha-clip pair.
        p.key = "d5867e8d96445a341ddb4d31fec07fef".to_owned();
        assert_eq!(p.creation_priority(), None);

        let mut solver = pipeline("compute", "vertex-constraint-solver");
        Arc::get_mut(&mut solver.shaders[0]).unwrap().background_shader = true;
        assert_eq!(solver.creation_priority(), Some(EARLY));
        assert!(!solver.screen);
        assert!(!solver.no_wait);
    }

    #[test]
    fn weathering_waits_in_the_background_and_promotes_on_demand() {
        let vs = pipeline("vertex", "weather-vs").shaders.remove(0);
        let mut ps = pipeline("pixel", "weather-ps").shaders.remove(0);
        Arc::get_mut(&mut ps).unwrap().background_shader = true;
        let tile = Arc::new(Pending::new(vec![vs, ps], None));
        assert_eq!(tile.creation_priority(), Some(EARLY));
        let ordinary = Arc::new(Pending::new(Vec::new(), None));
        let mut queue = Queue::new();
        assert_eq!(queue.push(&tile, EARLY), Some(true));
        assert_eq!(queue.push(&ordinary, REQUESTED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(false, 0).unwrap(), &ordinary));
        assert!(queue.pop(true, 0).is_none());
        if slow_limit() != usize::MAX {
            assert!(queue.pop(false, 0).is_none());
        }
        assert_eq!(queue.push(&tile, REQUESTED), Some(false));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &tile));
        assert!(queue.pop(false, 1).is_none());
    }

    #[test]
    fn early_skinning_uses_only_the_observed_compute_producers() {
        let mode = std::env::var_os("VICTORY_EARLY_PED_SKINNING").is_none_or(|v| v != "0");
        for hash in CHARACTER_COMPUTE {
            let p = pipeline("compute", hash);
            assert_eq!(p.ped_skinning_warmup, Some(mode));
            assert!(!p.screen);
            assert!(!p.no_wait);
        }
        for p in [
            pipeline("compute", "75bd00da58a1615c"), // CSComputeSkinningUmWindVelocity
            pipeline("compute", "87bf9e3f2bf2f052"), // paraboloid shadow cull
            pipeline("vertex", "3a79195f06d3ed85"),
        ] {
            assert_eq!(p.ped_skinning_warmup, None);
            assert!(!p.scene_input);
        }
    }

    /// The standard and motion passes first requested in the cell must all
    /// be selectable before any dispatch, with no learned pipeline history.
    #[test]
    fn cold_character_chain_is_admitted_at_creation() {
        let mode = std::env::var_os("VICTORY_EARLY_PED_SKINNING").is_none_or(|v| v != "0");
        let mut queue = Queue::new();
        let ordinary = Arc::new(Pending::new(Vec::new(), None));
        assert_eq!(queue.push(&ordinary, REQUESTED), Some(true));
        // Both cold captures first bound these programs tens of seconds before completion.
        let group = ["24f989b98dcb03f0", "36e010b53acffd77", "82a2ad6d07417d36", "904e7a51e3fab26c"]
            .map(|hash| Arc::new(pipeline("compute", hash)));
        for p in &group {
            assert!(!p.used.load(Ordering::Relaxed));
            if mode {
                assert_eq!(p.creation_priority(), Some(REQUESTED));
                assert_eq!(queue.push(p, REQUESTED), Some(true));
            } else {
                assert_eq!(p.creation_priority(), None);
            }
        }
        if mode {
            assert!(queue.pop(true, 1).is_none());
            for expected in &group {
                assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), expected));
                assert_eq!(queue.push(expected, REQUESTED), None);
            }
        }
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &ordinary));
        assert!(queue.pop(false, 1).is_none());
        let screen = pipeline("compute", "ebe4e53f031f5249"); // standard variant 9
        assert!(screen.scene_input && screen.screen);
        assert_eq!(screen.creation_priority(), Some(REQUESTED));
    }

    #[test]
    fn cold_skinning_is_claimed_before_demand_without_taking_a_screen_worker() {
        let mut producer = pipeline("compute", "3a79195f06d3ed85");
        // A private key keeps this cold in the shared in-memory library
        // even if another test has drawn with the same shader.
        producer.key = "cold-skinning-first-demand".into();
        producer.ped_skinning_warmup = Some(false);
        assert_eq!(producer.creation_priority(), None);
        producer.ped_skinning_warmup = Some(true);
        let priority = producer.creation_priority().unwrap();

        let mut queue = Queue::new();
        let world = Arc::new(Pending::new(Vec::new(), None));
        let mut resolve = Pending::new(Vec::new(), None);
        resolve.no_wait = true;
        let resolve = Arc::new(resolve);
        let producer = Arc::new(producer);
        assert_eq!(queue.push(&resolve, REQUESTED), Some(true));
        assert_eq!(queue.push(&world, REQUESTED), Some(true));
        assert_eq!(queue.push(&producer, priority), Some(true));
        assert!(queue.pop(true, 1).is_none());

        // The general worker owns the shader bytes even if the title drops
        // its reference. A cached translation refusal needs no D3D device.
        assert!(producer.shaders[0].translated.set(None).is_ok());
        let title = Arc::downgrade(&producer);
        drop(producer);
        let job = queue.pop(false, 1).unwrap();
        let producer = title.upgrade().unwrap();
        assert!(Arc::ptr_eq(&job, &producer));
        job.make();
        assert!(!producer.used.load(Ordering::Relaxed));
        assert!(matches!(producer.made.get(), Some(None)));
        assert!(ready(&producer).is_none());
        assert!(producer.used.load(Ordering::Relaxed));
        assert_eq!(queue.push(&producer, REQUESTED), None);
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &world));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &resolve));
        assert!(resolve.as_resolve.load(Ordering::Relaxed));
        assert!(queue.pop(false, 1).is_none());
    }

    /// Offline fixture for the guest CreateComputePipelineState path. Supply
    /// the three original <hash>.dxbc containers in VICTORY_TEST_SKINNING_DIR.
    #[cfg(feature = "diagnostics")]
    #[test]
    #[ignore = "requires the three title shaders and VICTORY_D3D12_WARP=1"]
    fn warp_prepares_skinning_before_first_request() {
        use super::super::{Bytecode, ComputeHead, PIPELINE_IIDS, create_compute, host_pipeline, pipeline, release};
        assert_eq!(std::env::var("VICTORY_D3D12_WARP").as_deref(), Ok("1"));
        assert!(std::env::var_os("VICTORY_D3D12_ADAPTER_LUID").is_none());
        let dir = std::path::PathBuf::from(std::env::var_os("VICTORY_TEST_SKINNING_DIR").unwrap());
        for hash in ["3a79195f06d3ed85", "a1d865bdfb3559eb", "53af89c0e1dccd2a"] {
            let bytes = std::fs::read(dir.join(format!("{hash}.dxbc"))).unwrap();
            let desc = ComputeHead {
                root: std::ptr::null(),
                stage: Bytecode { code: bytes.as_ptr(), size: bytes.len() },
            };
            let mut title = std::ptr::null();
            assert_eq!(create_compute(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut title), 0);
            drop(bytes);
            let p = &pipeline(title).host;
            assert_eq!(hashes(p), hash);
            assert_eq!(p.ped_skinning_warmup, Some(true));
            // Give the real worker headroom without making the first dispatch
            // queue or wait for anything. Use its completion signal as a barrier.
            let (lock, done) = &DONE;
            let guard = lock.lock().unwrap();
            let (guard, _) = done.wait_timeout_while(guard, Duration::from_secs(30), |_| p.made.get().is_none()).unwrap();
            drop(guard);
            assert!(!p.used.load(Ordering::Relaxed));
            assert!(matches!(p.made.get(), Some(Some(_))), "{hash} missing before first use");
            assert!(host_pipeline(title).unwrap().compute);
            assert_eq!(release(title), 0);
        }
    }

    #[test]
    fn worker_count_follows_the_processors_and_the_switch() {
        assert_eq!(worker_count(None, 1), 2);
        assert_eq!(worker_count(None, 24), 16);
        assert_eq!(worker_count(None, 64), 16);
        assert_eq!(worker_count(Some(0), 24), 1);
        assert_eq!(worker_count(Some(20), 24), 20);
        assert_eq!(worker_count_for(None, 8, true), 6);
        assert_eq!(worker_count_for(None, 16, true), 8);
        assert_eq!(worker_count_for(None, 24, true), 8);
        assert_eq!(worker_count_for(Some(12), 8, true), 12);
    }

    /// A first use queues the pipeline and, within the budget, gets the
    /// worker's answer (here: no host pipeline for no shaders).
    #[test]
    fn first_use_is_made_by_a_worker() {
        let p = Arc::new(Pending::new(Vec::new(), None));
        assert!(ready(&p).is_none());
        assert_ne!(p.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        let started = Instant::now();
        while p.made.get().is_none() && started.elapsed() < Duration::from_secs(10) {
            std::thread::yield_now();
        }
        assert!(matches!(p.made.get(), Some(None)));
    }

    /// A pipeline left out on purpose (a ray-tracing resolve without the structure builder)
    /// is never queued, so never made: it is counted as left out, and named so, not as
    /// "being made" (some 630 indirect dispatches a frame were, in every gameplay frame).
    #[test]
    fn pipelines_left_out_are_counted_and_never_queued() {
        let mut p = Pending::new(Vec::new(), None);
        p.left_out = Some("shades ray-tracing hits without BVH, left out");
        let p = Arc::new(p);
        let before = LEFT_OUT.load(Ordering::Relaxed);
        assert!(ready(&p).is_none());
        assert!(ready(&p).is_none());
        assert!(!now(&p));
        assert_eq!(p.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        assert!(p.made.get().is_none());
        assert!(LEFT_OUT.load(Ordering::Relaxed) >= before + 2);
        #[cfg(feature = "diagnostics")]
        assert_eq!(
            missing(&p).as_deref(),
            Some("left out on purpose: shades ray-tracing hits without BVH, left out")
        );
    }

    #[test]
    fn pending_pipeline_is_recorded_for_the_next_launch() {
        let mut p = Pending::new(Vec::new(), None);
        p.key = "pending-pipeline-test".to_owned();
        // Simulate a worker that has taken the job but cannot finish it yet.
        p.queue_state.store(MAKING, Ordering::Relaxed);
        let p = Arc::new(p);

        assert!(!super::super::library::wanted_early(&p.key));
        assert!(ready(&p).is_none());
        assert!(matches!(p.made.get(), Some(None)), "compute creation completes even beyond the frame budget");
        assert!(super::super::library::wanted_early(&p.key));
    }

    #[test]
    fn draws_promote_early_pipelines_without_claiming_them_twice() {
        let earlier = Arc::new(Pending::new(Vec::new(), None));
        let promoted = Arc::new(Pending::new(Vec::new(), None));
        let requested = Arc::new(Pending::new(Vec::new(), None));
        let mut queue = Queue::new();

        assert_eq!(queue.push(&earlier, EARLY), Some(true));
        assert_eq!(queue.push(&promoted, EARLY), Some(true));
        assert_eq!(queue.push(&requested, REQUESTED), Some(true));
        assert_eq!(queue.push(&promoted, REQUESTED), Some(false));
        assert_eq!(queue.push(&promoted, REQUESTED), None);

        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &requested));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &promoted));
        assert_eq!(queue.push(&promoted, REQUESTED), None);
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &earlier));
        assert!(queue.pop(false, 1).is_none());
    }

    #[test]
    fn pipelines_known_to_take_long_leave_workers_for_the_others() {
        let new = || Arc::new(Pending::new(Vec::new(), None));
        let (long, longer, asked, quick) = (new(), new(), new(), new());
        let mut queue = Queue::new();
        for p in [&long, &longer, &asked] {
            assert_eq!(queue.push_as(p, EARLY, true), Some(true));
        }
        assert_eq!(queue.push_as(&quick, EARLY, false), Some(true));
        // The quick one first, then one long one at a time; one a draw asks
        // for waits for nobody.
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &quick));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &long));
        assert!(queue.pop(false, 1).is_none());
        assert_eq!(queue.push_as(&asked, REQUESTED, true), Some(false));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &asked));
        assert!(!asked.was_slow.load(Ordering::Relaxed));
        assert!(queue.pop(false, 1).is_none());
        queue.slow_now -= 1;
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &longer));
        assert!(queue.pop(false, 1).is_none());
    }

    /// Passes over the screen go before all others, and workers of their own
    /// take nothing else.
    #[test]
    fn passes_over_the_screen_go_first() {
        let of = |screen| {
            let mut p = Pending::new(Vec::new(), None);
            p.screen = screen;
            Arc::new(p)
        };
        let (world, screen) = (of(false), of(true));
        let mut queue = Queue::new();
        assert_eq!(queue.push(&world, REQUESTED), Some(true));
        assert_eq!(queue.push(&screen, REQUESTED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(true, 1).unwrap(), &screen));
        assert!(queue.pop(true, 1).is_none());
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &world));
    }
}
