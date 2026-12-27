//! The warm manifest: for each title pipeline made in an earlier run of the
//! same build, the name of its blob on disk (`super::blobs::name`), so that a
//! start after the first passes over a pipeline made only for its blob
//! (`super::make`, `Pending::make`) without translating its shaders or
//! describing its host pipeline (`HostPipeline::new`) to learn that name.
//!
//! Ported from JackDanielsCity (`gamingwithhomie69/jackdanielscity` `pipeline/manifest.rs`,
//! GPL-3.0-or-later) and adapted to JACKDANIELS's shader-cache identity and runtime
//! switches. Per-identity storage adapted from wh0am-i
//! (skuza-oss/jackdaniels#1314).
//!
//! A blob's name is a hash of the host description, which follows from the
//! title pipeline's key only for one build of everything between them: the
//! executable (translator, root signatures, the host's description of the
//! state), the translation's settings ([`translation_settings`]), the
//! screen effects left out (`crate::shader_cache::postfx_asked`), the
//! shader replacements, the static samplers' places (`super::samplers`), the
//! host's D3D12 runtime and the environment's switches. The file holds a hash
//! of all of them ([`Parts`]); each identity has its own file and its header
//! must still match. A name with this run's own sampler places is never
//! kept ([`note`]). A pipeline passed over by the manifest still has its blob
//! checked on disk (`super::blobs::on_disk`), so a missing or deleted blob is
//! made as before.
//!
//! Each `warm-manifest-v2-<identity>.bin` beside the blobs holds [`MAGIC`], the
//! identity (32 bytes), then records in strictly increasing key order. Each
//! record pairs a 16-byte title pipeline key with a 16-byte blob name. The
//! final 32 bytes are the BLAKE3 digest of the header and all records. A
//! damaged manifest is discarded in full because even an incorrect name can
//! refer to a usable blob for a different pipeline. When entries change,
//! `super::blobs::save_created` publishes the whole file by atomic rename.
//!
//! `JACKDANIELS_WARM_MANIFEST` (read as `jackdaniels_core::switch::word_in` reads a word):
//! unset, empty, `1`, `on`, `true` or `yes` on; `0`, `off`, `false` or `no`
//! off; `verify` makes each pipeline the manifest would pass over anyway and
//! warns of an entry whose name differs. Any other value warns and is on.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, OnceLock};

use jackdaniels_shader::emit::Strips;

const FILE_PREFIX: &str = "warm-manifest-v2-";
/// Keep a few configurations across upgrades without accumulating a file per executable forever.
const KEEP_MANIFESTS: usize = 8;
const MAGIC: &[u8; 8] = b"VICMAN02";
/// The first of the identity's parts: a change of the format or of what a
/// name follows from changes it.
const VERSION: &[u8] = b"warm-manifest-v2";
const IDENTITY: usize = 32;
const HEADER: usize = MAGIC.len() + IDENTITY;
const RECORD: usize = 32;

/// Variables of these names change nothing a blob's name follows from:
/// runtime knobs, logging, UI/presentation toggles, stall and crash
/// diagnostics, and this switch itself.
const RUNTIME_ONLY: &[&str] = &[
    "JACKDANIELS_MESH_DRAIN",
    "JACKDANIELS_QUEUE_COALESCE",
    "JACKDANIELS_CACHE_GC",
    "JACKDANIELS_CACHE_GC_GRACE_DAYS",
    // The view-age switch (`texevents`): whether a streamed texture's view
    // is made ahead and its slot held, or the young ones only counted. It
    // is read at record time and reaches no pipeline's description, so an
    // A/B of it keeps the manifest.
    "JACKDANIELS_VIEW_AGE",
    // These waits affect command recording only, never the pipeline description.
    "JACKDANIELS_RTAS_COPY_BARRIER",
    // Profile storage is independent of pipeline descriptions. The actual
    // post-processing settings are hashed separately in identity_now.
    "JACKDANIELS_DATA_DIR",
    "JACKDANIELS_LOADED_DETILE",
    "JACKDANIELS_SDL",
    "JACKDANIELS_UPLOAD_ARENA_SHARED",
    "JACKDANIELS_UPLOAD_ARENA_AHEAD",
    "JACKDANIELS_HEAP_GROW_ONE",
    "JACKDANIELS_UPLOAD_HEAP_RETAIN",
    "JACKDANIELS_HOST_RAM_FLOOR_MB",
    "JACKDANIELS_ASYNC_RESIDENT",
    "JACKDANIELS_MIPS_READ_POOL",
    "JACKDANIELS_TEXEVENTS_DEFER_BLOCKED",
    "JACKDANIELS_TEXEVENTS_WAIT_LOG",
    "JACKDANIELS_ADAPTIVE_MIP_LIMITS",
    "JACKDANIELS_TEXTURE_ALLOC_INFO_CACHE",
    "JACKDANIELS_TEXTURE_AT_CACHE",
    "JACKDANIELS_TEXHEAP_FAST_SEARCH",
    "JACKDANIELS_CARD_HEAP_MB",
    "JACKDANIELS_GEOMETRY_CHUNK_MB",
    "JACKDANIELS_GEOMETRY_FULLEST_FIRST",
    "JACKDANIELS_FED_DIRECT",
    "JACKDANIELS_RT_TRANSIENT_POOL",
    "JACKDANIELS_RT_COMPACT_SEGREGATE",
    "JACKDANIELS_GUARD_RT_DISPATCH",
    "JACKDANIELS_RT_FULL_TLAS",
    "JACKDANIELS_RT_SCOPED_BARRIERS",
    "JACKDANIELS_RT_PREBUILD_MEMO",
    // Structure build diagnostics and ordering (#1568, #4910).
    "JACKDANIELS_RT_SERIAL_BUILDS", "JACKDANIELS_RT_BUILD_LOG",
    "JACKDANIELS_RT_ORDER_POSITION_COPIES", "JACKDANIELS_RT_MAX_BATCH", "JACKDANIELS_RT_STAGE_POST_BUILD",
    "JACKDANIELS_INDIRECT_ADAPTIVE_SPLIT",
    "JACKDANIELS_CLAMP_HOIST",
    "JACKDANIELS_BIND_UNIFIED",
    "JACKDANIELS_INLINE_COMPUTE_V2", "JACKDANIELS_INLINE_GRAPHICS_BIND",
    "JACKDANIELS_TEXTURE_ASYNC_UPLOAD",
    "JACKDANIELS_CARD_PRELUDE",
    "JACKDANIELS_SAFECOPY_SSE2_CUTOFF",
    "JACKDANIELS_SAFECOPY_COMPACT",
    // Whether the title's cache write-back loop runs after its range is
    // heard (`apps/jackdaniels` `heap_events`): no byte of any buffer follows.
    "JACKDANIELS_SKIP_TITLE_CLWB",
    // Which thread holds which lock while a close's bytes are copied, and
    // whether a close with the bytes its copy holds goes up again
    // (`crate::shadow`): the same bytes on the card either way.
    "JACKDANIELS_UNLOCK_COPY_OFFLOCK",
    "JACKDANIELS_UNLOCK_SKIP_UNCHANGED",
    // How a piece's system copy is read on its way up (`crate::pieces`).
    "JACKDANIELS_PIECES_READ_IN_PLACE",
    "JACKDANIELS_DESCRIPTOR_SINGLE_PASS",
    "JACKDANIELS_DESC_READ_YIELD",
    "JACKDANIELS_DESCRIPTOR_COARSE_STRIPES",
    "JACKDANIELS_DSTORAGE_STARVATION_GUARD",
    "JACKDANIELS_DSTORAGE_ZLIB_ROTATE",
    "JACKDANIELS_FRAME_BATCH_POOL",
    "JACKDANIELS_FRAME_BATCH_RECOVERY",
    "JACKDANIELS_OPUS_AVX2_SILK",
    "JACKDANIELS_HOT_FLAGS_CACHE",
    "JACKDANIELS_THIN_BOOST_CAP_STREAMING",
    "JACKDANIELS_THIN_STEAL_SMALLEST",
    "JACKDANIELS_THIN_PREFIX_FLUSH",
    // Who translates lists when, never what is translated.
    "JACKDANIELS_THIN_PRIORITY_HOLD",
    "JACKDANIELS_THIN_TAIL_BOOST",
    "JACKDANIELS_THIN_SPIN_US",
    "JACKDANIELS_THIN_BACKGROUND_MAX",
    "JACKDANIELS_THIN_BACKGROUND_PHASE",
    "JACKDANIELS_STREAM_SCORE",
    "JACKDANIELS_DSTORAGE_SHIELD",
    "JACKDANIELS_STREAM_SPEED_RULE",
    "JACKDANIELS_THIN_ADAPTIVE_SHED",
    "JACKDANIELS_THIN_EARLY_LARGE",
    "JACKDANIELS_STAGE_QUICK_META",
    "JACKDANIELS_COPY_SIMPLE_FAST_WRITE",
    "JACKDANIELS_COMPACT_TRANSIENT_CACHE",
    "JACKDANIELS_SWAP_BUFFERS",
    "JACKDANIELS_BUFFER_SEQ_ISOLATE",
    "JACKDANIELS_POOL_PACK",
    "JACKDANIELS_UHD_PACK",
    "JACKDANIELS_PLACED_UNMAP_EVICT",
    "JACKDANIELS_RESIDENCY_ALIAS_POOL",
    "JACKDANIELS_RESIDENCY_IDLE_LOW",
    "JACKDANIELS_RR_MENU_PLAIN",
    "JACKDANIELS_PLACED_DROP_EVICT",
    "JACKDANIELS_EVIDENCE_TELEMETRY",
    "JACKDANIELS_EVIDENCE_INVENTORY",
    "JACKDANIELS_EVIDENCE_TEST_SOURCE_FALLBACK",
    "JACKDANIELS_TEX_BLOCK_MB",
    "JACKDANIELS_RECORD_PRIORITY",
    "JACKDANIELS_PRIORITY_BOOST",
    "JACKDANIELS_TITLE_PRIORITY_MAX",
    "JACKDANIELS_CORES",
    "JACKDANIELS_AUDIO_CORES",
    "JACKDANIELS_AUDIO_LOGICAL_CAP",
    "JACKDANIELS_AUDIO_BUFFER_MS",
    "JACKDANIELS_AUDIO_MMCSS",
    "JACKDANIELS_AUDIO_TIMING",
    "JACKDANIELS_MIXER_CADENCE",
    "JACKDANIELS_THIN_PRIORITY",
    "JACKDANIELS_THIN_CORES",
    "JACKDANIELS_THIN_THREADS",
    "JACKDANIELS_THIN_CAP_16T",
    "JACKDANIELS_THIN_EARLY_PRIORITY",
    "JACKDANIELS_THIN_LARGEST_FIRST",
    "JACKDANIELS_THIN_STREAM_YIELD",
    "JACKDANIELS_SL_REFLEX_LIMIT",
    "JACKDANIELS_SL_REFLEX_MARKERS_OPT",
    "JACKDANIELS_SL_REFLEX_SLEEP",
    "JACKDANIELS_D3D12_BG_MODE",
    // Changes barriers and markers in lists, no pipeline. The launcher sets
    // it for a few runs after a graphics failure.
    "JACKDANIELS_D3D12_DRED",
    "JACKDANIELS_REFLEX_WITH_XEFG",
    "JACKDANIELS_REFLEX_CPU_SLEEP",
    "JACKDANIELS_THIN_TRACE_MS",
    "JACKDANIELS_PSO_BIND_TRACE_US",
    "JACKDANIELS_PSO_PREBIND",
    "JACKDANIELS_PSO_ACTIVITY",
    "JACKDANIELS_BG_ECORES",
    "JACKDANIELS_PIPELINE_BANNER",
    // Scheduling and input switches do not change a PSO (hodenbaer #1201).
    "JACKDANIELS_PIPELINE_WORKERS",
    "JACKDANIELS_PIPELINE_RECOVERY",
    // How a submission is split for the queue (`host::sendprep`).
    "JACKDANIELS_SEND_AS_PREPARED",
    "JACKDANIELS_SEND_AS_PREPARED_PARTS",
    "JACKDANIELS_SEND_AS_PREPARED_MIN_WEIGHT",
    "JACKDANIELS_SEND_AS_PREPARED_MAX_INFLIGHT",
    "JACKDANIELS_DEFER_CLOSE",
    "JACKDANIELS_BATCH_DETILE",
    "JACKDANIELS_SYNC_LOG",
    "JACKDANIELS_NV_COMPILER_PRIO",
    "JACKDANIELS_THROTTLE_NV_COMPILER",
    "JACKDANIELS_LAZY_PIPELINES",
    "JACKDANIELS_LAZY_DRAWN_REPLAY",
    "JACKDANIELS_CUT_PSO_PRELOAD",
    "JACKDANIELS_WARM_SIBLINGS",
    "JACKDANIELS_IN_WORLD_PIPELINE_WORKERS",
    "JACKDANIELS_HITCH_MS",
    "JACKDANIELS_SNAPSHOT_WIPE",
    "JACKDANIELS_SNAPSHOT_SCATTER",
    "JACKDANIELS_RR_PREWARM_SR",
    "JACKDANIELS_RR_FRESH_FRAMES",
    // The raw forms are pipelines of their own, made beside the title's.
    "JACKDANIELS_RR_RAW",
    "JACKDANIELS_RR_IN_ORDER",
    // Read by diagnostics builds only: values of the raw passes, no pipeline of the title's.
    "JACKDANIELS_RR_RAW_KEEP", "JACKDANIELS_RR_RAW_SPECMV", "JACKDANIELS_RR_RAW_WORDS", "JACKDANIELS_RR_RAW_FAULT",
    "JACKDANIELS_PREPARE_FORCE_PIPELINES",
    "JACKDANIELS_PRELOAD",
    "JACKDANIELS_KEEP_GRAPHICS_PIPELINES",
    "JACKDANIELS_DRIVER_CACHE_TRIM", "JACKDANIELS_DRIVER_CACHE_WARM", "JACKDANIELS_KEEP_MIN_FREE_MB",
    "JACKDANIELS_TILES_AFTER_COPIES", "JACKDANIELS_COMPILER_GUARD",
    // Resource placement and which thread records the same command lists.
    "JACKDANIELS_PLACE_MOVE", "JACKDANIELS_COPY_ADMIT_RESERVE_MB", "JACKDANIELS_COPY_SLAB_BUDGET", "JACKDANIELS_COPY_SLAB_BINS", "JACKDANIELS_COPY_SLAB_REUSE",
    "JACKDANIELS_BIND_SPARE_TRIM", "JACKDANIELS_IDLE_INDIRECT_CAP_MB",
    "JACKDANIELS_ASYNC_CLOSE", "JACKDANIELS_CBV_SCRATCH_REUSE", "JACKDANIELS_SECONDARY_MIP_BIAS",
    // Changes pipelines, but so does the settings file: `Parts::aniso16` has the outcome.
    "JACKDANIELS_ANISO_16",
    // Three switches in a table of the title's (`apps/jackdaniels`, `gi_ultra`); no shader changes.
    "JACKDANIELS_FULL_REFLECTIONS",
    "JACKDANIELS_SHADOW_SLABS", "JACKDANIELS_COPY_SLAB", "JACKDANIELS_DEFER_LISTS", "JACKDANIELS_ALLOCATOR_RESETS",
    // How many host lists take the same title recordings, in the same order.
    "JACKDANIELS_CARRIERS", "JACKDANIELS_CARRIER_SMALL_WORDS", "JACKDANIELS_CARRIER_MAX_WORDS", "JACKDANIELS_CARRIER_MAX_SEGMENTS",
    "JACKDANIELS_CARRIER_RUN_WORDS",
    "JACKDANIELS_KEEP_DRAWN_PIPELINES",
    "JACKDANIELS_KEEP_WORLD_LOAD",
    "JACKDANIELS_KEPT_MIPS_MB",
    "JACKDANIELS_KEPT_HOLES_CREDIT",
    "JACKDANIELS_QUAD_PREWARM",
    "JACKDANIELS_QUAD_VARIANT_WAIT",
    "JACKDANIELS_PIPELINE_WAIT_MS",
    "JACKDANIELS_PIPELINE_HOLD_PRIORITY",
    "JACKDANIELS_PIPELINE_BLOBS_MEMORY_MB",
    "JACKDANIELS_WORKER_STACK_MB",
    "JACKDANIELS_LOG",
    "JACKDANIELS_LOG_FILE",
    "JACKDANIELS_CARD_TIMES",
    "JACKDANIELS_CARD_WAIT",
    "JACKDANIELS_CARD_WAIT_BOUND_S",
    // Private recording paths, sample position and pacing have no effect
    // on translated title shaders or the pipeline descriptions they use.
    "JACKDANIELS_CAPTURE",
    "JACKDANIELS_CAPTURE_FULLRES",
    "JACKDANIELS_CAPTURE_WORLD",
    "JACKDANIELS_CAPTURE_WORLD_EVERY",
    "JACKDANIELS_CAPTURE_FRAMES",
    "JACKDANIELS_REPLAY_CAPTURE",
    "JACKDANIELS_REPLAY_AFTER",
    "JACKDANIELS_REPLAY_LIVE",
    "JACKDANIELS_REPLAY_UNPACED",
    "JACKDANIELS_TABLE_REPLAY_CAPTURE",
    "JACKDANIELS_TABLE_REPLAY_AFTER",
    "JACKDANIELS_TRACY_FINE",
    "JACKDANIELS_TRACY_WAIT",
    "JACKDANIELS_WARM_MANIFEST",
    "JACKDANIELS_STALL_S",
    "JACKDANIELS_STACKS",
    "JACKDANIELS_STACKS_AT_KILL",
    "JACKDANIELS_TITLE_WATCHDOG",
    "JACKDANIELS_SUBMIT_AHEAD",
    // Which thread waits for a submission's lists.
    "JACKDANIELS_SUBMIT_AHEAD_TRANSLATE",
    "JACKDANIELS_HIDE_PIPELINE_BANNER",
    "JACKDANIELS_GAME_LANGUAGE",
    "JACKDANIELS_WEATHER",
    "JACKDANIELS_WEATHER_FIX",
    "JACKDANIELS_RAIN_FIX",
    // A CPU patch of the title's letterbox height: no shader or pipeline changes.
    "JACKDANIELS_NO_LETTERBOX",
    "JACKDANIELS_VSYNC",
    "JACKDANIELS_SL_PRELOAD",
    "JACKDANIELS_SWAPCHAIN_BUFFERS",
    "JACKDANIELS_NO_TEARING",
    "JACKDANIELS_PERF_OVERLAY",
    "JACKDANIELS_PANEL_SCALE",
    "JACKDANIELS_PANEL_POSITION",
    "JACKDANIELS_MENU_SCALE",
    "JACKDANIELS_OVERLAY_OPACITY",
    "JACKDANIELS_PANEL_KEY",
    "JACKDANIELS_HDR_PAPER_WHITE",
    "JACKDANIELS_HDR_MAX_NITS",
    "JACKDANIELS_HDR_REFRESH",
    "JACKDANIELS_COLOR_FILTER",
    "JACKDANIELS_OVERLAY_THEME",
    "JACKDANIELS_SHARPENING",
    "JACKDANIELS_SHARPENER",
    "JACKDANIELS_SHARPEN_RCAS_TILE",
    "JACKDANIELS_DLSS_PRESET",
    "JACKDANIELS_RR_PRESET",
    "JACKDANIELS_XESS_FG",
    // The hosted ultrawide UI plane only changes the title's buffer layout.
    "JACKDANIELS_UW_MAP",
    // Frame pacing and memory reporting do not change pipeline descriptions.
    "JACKDANIELS_FRAME_RATE",
    "JACKDANIELS_FRAME_PACING",
    "JACKDANIELS_FRAME_WAITABLE_TIMER", "JACKDANIELS_PRESENT_GATE",
    "JACKDANIELS_FRAME_FLIP_CAP_ONLY",
    "JACKDANIELS_FRAME_CATCH_UP",
    "JACKDANIELS_FLIP_REBASE",
    "JACKDANIELS_PRESENT_MAX_INFLIGHT",
    "JACKDANIELS_MEM_LOG",
    "JACKDANIELS_INSTANCE_LIST_GUARD",
    "JACKDANIELS_WINDOW_FENCE",
    "JACKDANIELS_RECORD_POOL",
    "JACKDANIELS_NR_DIRECT_LEGACY",
    // Input and prompts. Keep these exact so an unrelated new switch
    // still participates in the identity by default.
    "JACKDANIELS_HIDE_PAD_CURSOR",
    "JACKDANIELS_MOUSE_RAW_BATCH",
    "JACKDANIELS_MOUSE_RAW_THREAD",
    "JACKDANIELS_INPUT_SCRIPT",
    "JACKDANIELS_CONTROLS",
    "JACKDANIELS_PROMPTS",
    // The controller's sound, haptics and connection, and which prompt icons
    // follow it: none of them reaches a pipeline.
    "JACKDANIELS_PROMPTS_LIVE_SYMBOLS",
    "JACKDANIELS_DS_SPEAKER",
    "JACKDANIELS_DS_SPEAKER_GAIN_DB",
    "JACKDANIELS_DS_BT_HAPTICS",
    "JACKDANIELS_DS_BT_BUFFER",
    "JACKDANIELS_DS_LINK",
    "JACKDANIELS_DS_GAME_AUDIO",
    "JACKDANIELS_MNK_BINDINGS",
    "JACKDANIELS_DS_TRIGGERS",
    "JACKDANIELS_DS_TRIGGER_STRENGTH",
    "JACKDANIELS_DS_TRIGGER_RUMBLE",
    "JACKDANIELS_DS_HAPTICS",
    "JACKDANIELS_DS_LIGHTBAR",
    "JACKDANIELS_DS_TOUCHPAD",
    "JACKDANIELS_DS_SDL",
    "JACKDANIELS_DUALSENSE",
    // Store entitlements, the DirectStorage cap and queue/thread layout.
    "JACKDANIELS_OWNED",
    "JACKDANIELS_DSTORAGE_CACHE_GB",
    "JACKDANIELS_DSTORAGE_PRIORITY",
    "JACKDANIELS_DSTORAGE_WORKERS",
    "JACKDANIELS_DSTORAGE_BARRIER_PRIO",
    "JACKDANIELS_DSTORAGE_LAND_PROTECT",
    "JACKDANIELS_DSTORAGE_TOPOLOGY_V2",
    "JACKDANIELS_INFLATE_CACHE_MB",
    "JACKDANIELS_INFLATE_STATS",
    "JACKDANIELS_ARENA_KEEP",
    // How long streamed title memory stays committed between hand-outs.
    "JACKDANIELS_STREAM_KEEP_COMMIT",
    "JACKDANIELS_SUBRENDER_WORKERS",
    "JACKDANIELS_ASYNC_COMPUTE",
    "JACKDANIELS_ASYNC_PRELUDE_SPLIT",
    "JACKDANIELS_CARD_CLOCK",
    "JACKDANIELS_HEAP_DIRECT",
    "JACKDANIELS_HEAP_DIRECT_SHARDED",
    "JACKDANIELS_HEAP_SCATTER",
    "JACKDANIELS_HEAP_GAP",
    // Which queue runs the same upload copies.
    "JACKDANIELS_PRELUDE_UPLOADS",
    "JACKDANIELS_COPY_QUEUE_PARALLEL",
    "JACKDANIELS_COMPUTE_RUN",
    "JACKDANIELS_WINE_STATIC_SAMPLER_ORDER", "JACKDANIELS_WINE_RESERVED_PAGES",
    "JACKDANIELS_DSTORAGE_STORE_ZLIB",
    "JACKDANIELS_DSTORAGE_ZLIB_CAP_MB",
    "JACKDANIELS_DSTORAGE_ZLIB_RECLAIM",
    "JACKDANIELS_INFLATE",
    "JACKDANIELS_DSTORAGE_CACHE_CHECK",
    "JACKDANIELS_STAGED_MEMO",
    "JACKDANIELS_DEPTH_READ_STICKY",
    "JACKDANIELS_CARRY_STREAM_ISOLATE",
    "JACKDANIELS_TRANSIENT_SKIP_RETIRED",
    "JACKDANIELS_TRANSIENT_TABLE_CACHE",
    "JACKDANIELS_TRANSIENT_KEEP_ON_STREAM",
    "JACKDANIELS_STAND_PREFETCH",
    "JACKDANIELS_BUNDLE_RECORD_CACHE",
    "JACKDANIELS_DSP_SIMD",
    "JACKDANIELS_OBJECT_DIRECT",
    "JACKDANIELS_BARRIER_MERGE",
    "JACKDANIELS_TRANSITION_RUNS",
    "JACKDANIELS_COALESCE_LIST_BARRIERS",
    "JACKDANIELS_COALESCE_MIXED_BARRIERS",
    "JACKDANIELS_STRIPED_SWEEP",
    "JACKDANIELS_VIEW_STRIPES",
    "JACKDANIELS_UPLOAD_TAILS",
    "JACKDANIELS_SHED_DXIL",
    "JACKDANIELS_COMPACT_TEXTURES",
    "JACKDANIELS_COMPACT_TIMING",
    "JACKDANIELS_GPU_DETILE",
    "JACKDANIELS_DLSS_KEEP_SR",
    "JACKDANIELS_RR_HOLD_FRAMES",
    "JACKDANIELS_RR_SPECULAR_MOTION",
    "JACKDANIELS_RR_HIT",
    "JACKDANIELS_RR_CAMERA",
    "JACKDANIELS_RR_CHECK",
    "JACKDANIELS_DLSS_BIAS_MASK",
    "JACKDANIELS_DLSS_MASK_COMBINE",
    "JACKDANIELS_MMCSS_RELAY",
    "JACKDANIELS_RESET_TARGET_VIEWS",
    "JACKDANIELS_ALIAS_TILED",
    "JACKDANIELS_ALIAS_SHARE",
    "JACKDANIELS_ALIAS_OWN",
    "JACKDANIELS_ALIAS_WHOLE",
    "JACKDANIELS_ALIAS_SHARE_MIN",
    // SDK discovery paths do not change the title's pipeline descriptions.
    "JACKDANIELS_DLSS_PATH",
    "JACKDANIELS_DLSS_INT8_DIR",
    "JACKDANIELS_STREAMLINE_DIR",
    "JACKDANIELS_FSR_PATH",
    "JACKDANIELS_XESS_PATH",
    "JACKDANIELS_LATEWARP_PATH",
    // Exit policy has no effect on pipeline descriptions.
    "JACKDANIELS_CLEAN_EXIT",
    "JACKDANIELS_CLEAN_EXIT_TIMEOUT_MS",
    // Serializes a PSO's first bind at run time. Pipelines and blobs are unchanged (#2624).
    "JACKDANIELS_PSO_FIRST_BIND_LOCK",
    // CPU scheduling, audio, streaming and promoted-stage cache knobs.
    "JACKDANIELS_DISABLE_ECOQOS",
    "JACKDANIELS_PROMOTED_STAGE_CACHE",
    "JACKDANIELS_PROMOTED_CONTENT_REPLAY",
    // Which of a list's own slots show a view: the same descriptors.
    "JACKDANIELS_VIEW_CACHE_HOST_KEY",
    "JACKDANIELS_HEAP_PASS_DEFER_WAIT",
    "JACKDANIELS_ENTRY_BUSY_DIRECT",
    "JACKDANIELS_TEXEVENT_THREADS",
    "JACKDANIELS_XMA_SIMD",
    "JACKDANIELS_SUBRENDER_LPT",
    "JACKDANIELS_SUBRENDER_FAST_POP",
    "JACKDANIELS_SUBRENDER_A2_FIRST",
    "JACKDANIELS_SUBRENDER_BOOST_PRIORITY",
    "JACKDANIELS_SUBRENDER_WAVE_BOOST",
    "JACKDANIELS_SUBRENDER_TARGETED_WAKE",
    "JACKDANIELS_SUBRENDER_LATE_PRODUCER",
    "JACKDANIELS_SUBRENDER_SKIP_YIELD",
    "JACKDANIELS_SUBRENDER_DEFER_WAKE",
    "JACKDANIELS_LPT_HOIST_DEP",
    "JACKDANIELS_LPT_DYNAMIC_POP",
    "JACKDANIELS_LIGHTING_SPLIT",
    "JACKDANIELS_LIGHTING_SPLIT_3WAY",
    "JACKDANIELS_LIGHTING_SPLIT_4WAY",
    "JACKDANIELS_LIGHTING_3WAY_SYNC",
    "JACKDANIELS_LIGHTING_A1_SYNC",
    "JACKDANIELS_LIGHTING_BOOST",
    "JACKDANIELS_LIGHTING_PROF",
    "JACKDANIELS_P11_SPLIT",
    "JACKDANIELS_RT_PHASE_BOOST",
    "JACKDANIELS_RT_COMPACT_PREBUILT",
    "JACKDANIELS_RT_COMPACT_MOST",
    "JACKDANIELS_RT_SLAB_HEAPS",
    // Read at run time only, never by the translator or a host description:
    // the Streamline swap chain's buffer count (`streamline`), whether helper
    // lists join the submission's batch (`host`), whether a dispatch tracing
    // an unbuilt top level is dropped (`rt`) and the camera-turn patch of the
    // title's code (`hooks`). (The display mode, DLSS jitter, PlayStation pad
    // and cache folder switches are in #2051 and #304.)
    "JACKDANIELS_SL_BUFFERS",
    "JACKDANIELS_FG_SPIN_US",
    "JACKDANIELS_COALESCE_SENDS",
    "JACKDANIELS_DROP_UNBUILT_RT",
    "JACKDANIELS_TURN_LIMIT",
    // Recovery from faults in the title's scripts (`jackdaniels-loader`).
    "JACKDANIELS_SCRIPT_GUARD",
    // Window placement only. Resolution and HDR still count separately.
    "JACKDANIELS_DISPLAY",
    "JACKDANIELS_WINDOW_MEMORY",
];
/// Nor do those with these prefixes.
const RUNTIME_ONLY_PREFIXES: [&str; 3] = ["JACKDANIELS_PRELOAD_", "JACKDANIELS_LOG_", "JACKDANIELS_FRAME_WARP"];

/// `JACKDANIELS_WARM_MANIFEST`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Verify,
}

/// The words `JACKDANIELS_WARM_MANIFEST` takes.
const WORDS: [&str; 9] = ["0", "off", "false", "no", "1", "on", "true", "yes", "verify"];

/// `JACKDANIELS_WARM_MANIFEST`'s mode: on unless an off word or `verify`; a value
/// that is none of [`WORDS`] warns and is on.
fn parse_mode(value: Option<&OsStr>) -> Mode {
    let Some(raw) = value else { return Mode::On };
    let lossy = raw.to_string_lossy();
    let said = lossy.trim();
    if said.is_empty() {
        return Mode::On;
    }
    match WORDS.iter().copied().find(|w| w.eq_ignore_ascii_case(said)) {
        Some("0" | "off" | "false" | "no") => Mode::Off,
        Some("verify") => Mode::Verify,
        Some(_) => Mode::On,
        None => {
            tracing::warn!(
                "JACKDANIELS_WARM_MANIFEST: {raw:?} is none of {}; ignored",
                WORDS.join(", ")
            );
            Mode::On
        }
    }
}

/// What `Pending::make` does with a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warm {
    /// Describes and makes it as without a manifest (`blobs::unless_on_disk`).
    Normal,
    /// Passes it over: its blob is on disk under the name the manifest has.
    Skip,
    /// Describes it as without a manifest and checks the name against it.
    Verify,
}

/// What `Pending::make` does with a pipeline made only for its blob
/// (`warming`), given whether the manifest has a name for it (`listed`) and
/// whether a blob of that name is on disk.
pub(crate) fn warm_decision(mode: Mode, warming: bool, listed: bool, on_disk: bool) -> Warm {
    if !warming || !listed || !on_disk {
        return Warm::Normal;
    }
    match mode {
        Mode::Off => Warm::Normal,
        Mode::On => Warm::Skip,
        Mode::Verify => Warm::Verify,
    }
}

/// Pipelines passed over by the manifest, and entries `verify` found wrong.
pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static MISMATCHED: AtomicU64 = AtomicU64::new(0);

type Entries = HashMap<[u8; 16], [u8; 16]>;

struct Loaded {
    generation: u64,
    mode: Mode,
    path: PathBuf,
    identity: [u8; IDENTITY],
    state: Mutex<State>,
    trimmed: Once,
}

struct State {
    entries: Entries,
    /// Changed since the file was read or written.
    dirty: bool,
}

static MANIFEST: OnceLock<Loaded> = OnceLock::new();
/// One save at a time, in the order their contents were taken.
static FLUSHING: Mutex<()> = Mutex::new(());

fn state(loaded: &Loaded) -> std::sync::MutexGuard<'_, State> {
    loaded.state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the manifest of this build, if it is on (`make::listed`, before
/// the listed pipelines are queued; until then every pipeline is made as
/// without one). Hashes the executable, on the calling thread.
pub(crate) fn load() {
    if MANIFEST.get().is_some() {
        return;
    }
    let mode = parse_mode(std::env::var_os("JACKDANIELS_WARM_MANIFEST").as_deref());
    if mode == Mode::Off {
        tracing::info!("pipeline warm manifest: off (JACKDANIELS_WARM_MANIFEST)");
        return;
    }
    let Some(dir) = super::blobs::entries_dir() else {
        tracing::debug!("pipeline warm manifest: off, the pipelines' blobs are not kept on disk");
        return;
    };
    let began = std::time::Instant::now();
    if crate::host::host().is_none() || !crate::shader_cache::check_warm_index() {
        return;
    }
    let generation = jackdaniels_shader::emit::settings_generation();
    let Some(identity) = identity_now(dir) else { return };
    let (loaded, found) = load_from(dir, identity, mode);
    if generation != loaded.generation || !crate::shader_cache::check_warm_index() {
        return;
    }
    let count = state(&loaded).entries.len();
    if MANIFEST.set(loaded).is_err() {
        return;
    }
    if super::evidence::session().is_some() && found == "current" {
        let _ = ORIGINAL_ENTRIES.set(count);
    }
    let ms = began.elapsed().as_millis() as u64;
    if count > 0 {
        tracing::info!(
            entries = count,
            file = found,
            ?mode,
            ms,
            "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed"
        );
        if mode == Mode::On {
            super::make::warm_manifest_loaded();
        }
    } else {
        tracing::info!(file = found, ?mode, ms, "pipeline warm manifest: no entries");
    }
}

fn manifest_path(dir: &Path, identity: &[u8; IDENTITY]) -> PathBuf {
    let hex = blake3::Hash::from_bytes(*identity).to_hex();
    dir.join(format!("{FILE_PREFIX}{hex}.bin"))
}

/// Rebuild missing or invalid manifests from the usual pipeline descriptions.
/// Leave both forms of unchecked v1 manifest untouched for downgrades.
fn load_from(dir: &Path, identity: [u8; IDENTITY], mode: Mode) -> (Loaded, &'static str) {
    let path = manifest_path(dir, &identity);
    let read = match std::fs::read(&path) {
        Ok(bytes) => decode(&bytes, &identity).ok_or("invalid manifest"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("none"),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "pipeline warm manifest: not read, written anew");
            Err("unreadable")
        }
    };
    let (entries, found) = match read {
        Ok(entries) => {
            // A fully warm configuration can run for months without a
            // checkpoint. Count a successful load for retention too, once
            // per process. Read-only caches remain usable.
            if path.symlink_metadata().is_ok_and(|m| m.is_file())
                && let Ok(file) = File::options().write(true).open(&path)
            {
                let _ = file.set_modified(std::time::SystemTime::now());
            }
            (entries, "current")
        }
        Err(reason) => (Entries::new(), reason),
    };
    let state = Mutex::new(State { entries, dirty: false });
    let loaded = Loaded {
        generation: jackdaniels_shader::emit::settings_generation(),
        mode,
        path,
        identity,
        state,
        trimmed: Once::new(),
    };
    (loaded, found)
}

fn active() -> Option<&'static Loaded> {
    MANIFEST.get().filter(|loaded| {
        loaded.generation == jackdaniels_shader::emit::settings_generation() && crate::shader_cache::warm_index_allowed()
    })
}

// Never count entries built or published during this run as warm reuse.
static ORIGINAL_ENTRIES: OnceLock<usize> = OnceLock::new();

pub(super) fn original_entries() -> Option<usize> {
    active()?;
    ORIGINAL_ENTRIES.get().copied()
}

/// The mode of a loaded manifest; [`Mode::Off`] without one.
pub(crate) fn mode() -> Mode {
    active().map_or(Mode::Off, |loaded| loaded.mode)
}

/// The blob's name the manifest has for the title pipeline with `key`.
pub(crate) fn expected(key: &str) -> Option<String> {
    let loaded = active()?;
    let key = hex16(key)?;
    let name = *state(loaded).entries.get(&key)?;
    Some(to_hex(&name))
}

/// The title pipeline with `key` was made, loaded or passed over under the
/// blob's name `name` (`blobs::take_last_name`). A key or name that is not
/// 32 lower-case hex digits is not kept. A name that holds this run's own
/// static sampler places (`run_own`, `super::samplers::take_run_own`) is not
/// kept either, and drops the key's entry: a later run never reads that blob,
/// and would pass the pipeline over for an older one of another name.
pub(crate) fn note(key: &str, name: Option<String>, run_own: bool) {
    let Some(loaded) = active() else { return };
    let mut state = state(loaded);
    if described_into(&mut state.entries, key, name.as_deref(), run_own) {
        state.dirty = true;
    }
}

/// [`note`] in `entries`; whether that changed them.
fn described_into(entries: &mut Entries, key: &str, name: Option<&str>, run_own: bool) -> bool {
    if run_own {
        return hex16(key).is_some_and(|key| entries.remove(&key).is_some());
    }
    name.is_some_and(|name| note_into(entries, key, name))
}

/// Puts `key`'s `name` in `entries`; whether that changed them.
fn note_into(entries: &mut Entries, key: &str, name: &str) -> bool {
    let (Some(key), Some(name)) = (hex16(key), hex16(name)) else { return false };
    entries.insert(key, name) != Some(name)
}

/// Drops the entry of the title pipeline with `key`.
pub(crate) fn forget(key: &str) {
    let (Some(loaded), Some(key)) = (active(), hex16(key)) else { return };
    let mut state = state(loaded);
    if state.entries.remove(&key).is_some() {
        state.dirty = true;
    }
}

/// `verify`: whether the name the pipeline with `key` was described under
/// (`actual`) is the one the manifest has; a mismatch is counted and said.
pub(crate) fn verified(key: &str, expected: &str, actual: Option<&str>) -> bool {
    if actual == Some(expected) {
        return true;
    }
    let n = MISMATCHED.fetch_add(1, Ordering::Relaxed);
    if n < 16 {
        tracing::warn!(
            pipeline = key,
            expected,
            actual = actual.unwrap_or("none"),
            "pipeline warm manifest: an entry names another blob than the pipeline's (JACKDANIELS_WARM_MANIFEST=verify), it is replaced"
        );
    }
    false
}

/// An executable change can rebuild the manifest entirely from existing
/// blobs. Neither new blob writes nor new title creations are required.
pub(super) fn waiting() -> bool {
    active().is_some_and(|loaded| state(loaded).dirty)
}

/// Writes the manifest if it changed (`blobs::save_created`): the number of
/// entries written, `None` without a manifest or a change. A failed write
/// is tried again at the next save.
pub(crate) fn flush() -> Option<io::Result<usize>> {
    let loaded = active()?;
    let drained = crate::cache_gc::ready();
    let result = flush_loaded(loaded);
    if drained && !matches!(result, Some(Err(_))) && !state(loaded).dirty {
        // A no-op checkpoint can be a fully warm start. GC independently
        // requires this exact snapshot to exist and verify on disk.
        crate::cache_gc::schedule(&loaded.path, decode, write_whole, || {
            active().is_some() && super::blobs::gc_idle()
        }, super::blobs::gc_removed);
    }
    result
}

fn flush_loaded(loaded: &Loaded) -> Option<io::Result<usize>> {
    let _one = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let (count, mut bytes) = {
        let mut state = state(loaded);
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        let entries = state.entries.iter().map(|(k, v)| (*k, *v));
        (entries.len(), snapshot(&loaded.identity, entries))
    };
    finish_snapshot(&mut bytes);
    match write_whole(&loaded.path, &bytes) {
        Ok(()) => {
            loaded.trimmed.call_once(|| trim_manifests(&loaded.path));
            tracing::debug!(
                entries = count,
                skipped = SKIPPED.load(Ordering::Relaxed),
                mismatched = MISMATCHED.load(Ordering::Relaxed),
                "pipeline warm manifest: written"
            );
            Some(Ok(count))
        }
        Err(e) => {
            state(loaded).dirty = true;
            Some(Err(e))
        }
    }
}

/// Retention only needs to recognize our own files. Reuse also requires the digest.
fn matches_header(header: &[u8; HEADER], identity: &[u8; IDENTITY]) -> bool {
    header.starts_with(MAGIC) && header[MAGIC.len()..] == identity[..]
}

/// Verify the entire snapshot before trusting any mapping.
fn decode(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
    let (body, digest) = bytes.split_last_chunk::<{ blake3::OUT_LEN }>()?;
    let (header, payload) = body.split_first_chunk::<HEADER>()?;
    let (records, tail) = payload.as_chunks::<RECORD>();
    if !matches_header(header, identity) || !tail.is_empty() || blake3::hash(body).as_bytes() != digest {
        return None;
    }
    let mut entries = Entries::with_capacity(records.len());
    let mut previous = None;
    for record in records {
        let (key, name) = record.split_first_chunk::<16>()?;
        if previous.is_some_and(|last| last >= key) {
            return None;
        }
        previous = Some(key);
        entries.insert(*key, name.try_into().ok()?);
    }
    Some(entries)
}

/// Copy the records directly into the file buffer while holding the state lock.
/// Allocate the digest space now so we can finish the snapshot in place.
fn snapshot(
    identity: &[u8; IDENTITY],
    entries: impl ExactSizeIterator<Item = ([u8; 16], [u8; 16])>,
) -> Vec<u8> {
    let end = HEADER + entries.len() * RECORD;
    let mut bytes = vec![0; end + blake3::OUT_LEN];
    bytes[..MAGIC.len()].copy_from_slice(MAGIC);
    bytes[MAGIC.len()..HEADER].copy_from_slice(identity);
    let (records, _) = bytes[HEADER..end].as_chunks_mut::<RECORD>();
    for (record, (key, name)) in records.iter_mut().zip(entries) {
        record[..16].copy_from_slice(&key);
        record[16..].copy_from_slice(&name);
    }
    bytes
}

/// Sort and hash after releasing the state lock. Reading each unique key
/// as big-endian preserves the v2 byte order without comparing blob names.
fn finish_snapshot(bytes: &mut [u8]) {
    let (body, digest) = bytes.split_at_mut(bytes.len() - blake3::OUT_LEN);
    let (records, tail) = body[HEADER..].as_chunks_mut::<RECORD>();
    debug_assert!(tail.is_empty());
    records.sort_unstable_by_key(|record| u128::from_be_bytes(*record.first_chunk().unwrap()));
    digest.copy_from_slice(blake3::hash(body).as_bytes());
}

/// Writes `bytes` to a temporary name beside `path`, renamed over it when
/// whole: the file under `path` is always a whole one.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_data()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Best effort after the first successful publication. Keep this file and
/// the most recently used others. Never walk blob buckets or touch the
/// older formats, temporary files, links or a file whose header doesn't match.
fn trim_manifests(current: &Path) {
    let Some(dir) = current.parent() else { return };
    let Ok(files) = std::fs::read_dir(dir) else { return };
    let mut others: Vec<_> = files.flatten().filter_map(|file| {
        let name = file.file_name();
        let hex = name.to_str()?.strip_prefix(FILE_PREFIX)?.strip_suffix(".bin")?;
        let identity = *blake3::Hash::from_hex(hex).ok()?.as_bytes();
        let path = file.path();
        if path == current || path != manifest_path(dir, &identity) || !file.file_type().ok()?.is_file() {
            return None;
        }
        Some((file.metadata().ok()?.modified().ok()?, path, identity))
    }).collect();
    if others.len() < KEEP_MANIFESTS {
        return;
    }
    others.sort_unstable();
    let mut kept = 1;
    for (modified, path, identity) in others.into_iter().rev() {
        let mut header = [0; HEADER];
        if File::open(&path).and_then(|mut f| f.read_exact(&mut header)).is_err()
            || !matches_header(&header, &identity)
        {
            continue;
        }
        if kept < KEEP_MANIFESTS {
            kept += 1;
            continue;
        }
        // Another process may have replaced this manifest during the scan.
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.modified().ok() == Some(modified)) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 32 lower-case hex digits as 16 bytes; `None` for anything else.
fn hex16(text: &str) -> Option<[u8; 16]> {
    let digits = text.as_bytes();
    if digits.len() != 32 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; 16];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(bytes)
}

fn to_hex(bytes: &[u8; 16]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(32), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

/// What a blob's name follows from, beyond the title pipeline's key.
#[derive(Clone)]
struct Parts {
    /// The blobs' folder (adapter, driver and PIX mode, or vkd3d-proton's host).
    dir: Vec<u8>,
    /// The executable's hash: the translator, the host's description of a
    /// pipeline and every other compiled part.
    exe: [u8; 32],
    /// The translation's settings ([`translation_settings`]); its sources
    /// are in [`Parts::exe`].
    translation: [u8; 32],
    /// The screen effects left out (`crate::shader_cache::postfx_asked`):
    /// given by the settings file, not the environment, they change the
    /// translation of the programs they strip and drop their replacements.
    postfx: Strips,
    diagnostics: bool,
    /// The shader replacements (`crate::shader_replace::identity`).
    replacements: [u8; 32],
    /// What the static samplers' places in a name are this run
    /// (`super::samplers::identity`): the list's, none, or this run's own.
    samplers: &'static [u8],
    /// Whether the static samplers filter at 16x (`crate::sampler::aniso16`):
    /// asked by the settings file or the environment.
    aniso16: bool,
    /// The loaded D3D12 runtime's modules: path and bytes.
    modules: [Vec<u8>; 2],
    /// The `JACKDANIELS_` and `VKD3D_` variables that may change a description.
    env: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Parts {
    fn identity(&self) -> [u8; IDENTITY] {
        let mut hash = blake3::Hasher::new();
        let mut part = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        part(VERSION);
        part(&self.dir);
        part(&self.exe);
        part(&self.translation);
        let postfx = self.postfx;
        part(&[postfx.vignette, postfx.gradient, postfx.dof, postfx.heat_haze].map(u8::from));
        part(&[u8::from(self.diagnostics)]);
        part(&self.replacements);
        part(self.samplers);
        part(&[u8::from(self.aniso16)]);
        for module in &self.modules {
            part(module);
        }
        part(&(self.env.len() as u64).to_le_bytes());
        for (key, value) in &self.env {
            part(key);
            part(value);
        }
        *hash.finalize().as_bytes()
    }
}

/// This run's identity, `None` (no manifest) if the executable cannot be read.
fn identity_now(dir: &Path) -> Option<[u8; IDENTITY]> {
    let exe = match exe_hash() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!(error = %e, "pipeline warm manifest: off, the executable cannot be read");
            return None;
        }
    };
    // Key the same active shadow variant as the pipeline workers. Without a
    // selected adapter there is no reliable replacement identity to reuse.
    crate::host::host()?;
    let parts = Parts {
        dir: dir.as_os_str().as_encoded_bytes().to_vec(),
        exe,
        translation: translation_settings(),
        // The settings file is read before the title runs (`jackdaniels_hle::settings::load`),
        // so before its first pipeline loads the manifest (`make::listed`).
        postfx: crate::shader_cache::postfx_asked(),
        diagnostics: cfg!(feature = "diagnostics"),
        replacements: crate::shader_replace::identity(),
        // After the host is made: its device primes the samplers.
        samplers: super::samplers::identity(),
        aniso16: crate::sampler::aniso16(),
        modules: [module("d3d12.dll"), module("D3D12Core.dll")],
        env: blob_env(std::env::vars_os()),
    };
    Some(parts.identity())
}

/// The settings a translation runs with, matching `crate::shader_cache::build`.
fn translation_settings() -> [u8; 32] {
    crate::shader_cache::translation_settings()
}

#[cfg(test)]
fn translation_settings_for(settings: &jackdaniels_shader::emit::EffectiveSettings) -> [u8; 32] {
    jackdaniels_shader::emit::settings_hash(settings)
}

fn exe_hash() -> io::Result<[u8; 32]> {
    let file = File::open(std::env::current_exe()?)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(*hash.finalize().as_bytes())
}

/// The loaded module `name`: its path and the bytes of its file, or that it
/// is not loaded.
fn module(name: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const ROOM: usize = 32_768;
    let mut out = name.as_bytes().to_vec();
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name; no reference is taken.
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if handle.is_null() {
        out.extend_from_slice(b": not loaded");
        return out;
    }
    let mut path = vec![0u16; ROOM];
    // SAFETY: a module's handle and a buffer of the length given.
    let length = unsafe { GetModuleFileNameW(handle, path.as_mut_ptr(), ROOM as u32) } as usize;
    let Some(path) = path.get(..length).filter(|p| !p.is_empty() && p.len() < ROOM) else {
        out.extend_from_slice(b": no path");
        return out;
    };
    let path = PathBuf::from(OsString::from_wide(path));
    out.extend_from_slice(b": ");
    out.extend_from_slice(path.as_os_str().as_encoded_bytes());
    match module_bytes(&path) {
        Ok(identity) => {
            out.push(1);
            out.extend_from_slice(&identity);
        }
        Err(e) => {
            out.push(0);
            out.extend_from_slice(format!(" unreadable {:?}", e.kind()).as_bytes());
        }
    }
    out
}

/// The bytes of the file at `path`, hashed: a replaced module changes this
/// even when its size and modification time are put back.
fn module_bytes(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(*hash.finalize().as_bytes())
}

/// Whether the variable `key` may change what a pipeline is described as.
fn affects_blobs(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("JACKDANIELS_") || key.starts_with("VKD3D_"))
        // Shared translation settings include the override and the selected mask.
        && key != "JACKDANIELS_AMD_FAST_FP"
        && !RUNTIME_ONLY.contains(&key.as_str())
        && !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Those of `vars` that [`affects_blobs`], sorted by name and value.
fn blob_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut env: Vec<_> = vars
        .filter(|(key, value)| {
            // Runtime carrier selection leaves base translation alone. Only
            // enabled variants require preparing a different set of PSOs.
            if ["JACKDANIELS_INLINE_COMPUTE_BIND", "JACKDANIELS_INLINE_COMPUTE_V2", "JACKDANIELS_INLINE_GRAPHICS_BIND"]
                .iter().any(|name| key.eq_ignore_ascii_case(OsStr::new(name)))
            {
                value == "1"
            } else {
                affects_blobs(key)
            }
        })
        .map(|(key, value)| (key.as_encoded_bytes().to_vec(), value.as_encoded_bytes().to_vec()))
        .collect();
    env.sort();
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(identity: &[u8; IDENTITY], entries: Vec<([u8; 16], [u8; 16])>) -> Vec<u8> {
        let mut bytes = snapshot(identity, entries.into_iter());
        finish_snapshot(&mut bytes);
        bytes
    }

    mod cache_gc {
        use super::*;

        #[test]
        fn profile_b_preserves_profile_a_compute_blobs_past_grace() -> io::Result<()> {
            use std::fs;
            let dir = fixture("gc-profiles")?;
            let root = dir.join("pipelines/blobs");
            let a = manifest_path(&root, &[1; IDENTITY]);
            let b = manifest_path(&root, &[2; IDENTITY]);
            let hash = |kind| super::super::super::blobs::name(kind, b"root", &[b"program"], "state");
            let compute = hash("compute");
            let graphics = hash("graphics");
            let path = |key: &str| root.join(&key[..2]).join(&key[2..]);
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86400);
            for key in [&compute, &graphics] {
                let file = path(key);
                fs::create_dir_all(file.parent().unwrap())?;
                let mut payload = b"VICBLOB1".to_vec();
                payload.extend(1u64.to_le_bytes());
                payload.extend([0; 17]);
                fs::write(&file, payload)?;
                File::options().write(true).open(&file)?.set_modified(old)?;
            }
            fs::write(&a, encode(&[1; IDENTITY], vec![(name(1), hex16(&graphics).unwrap())]))?;
            let run = |path: &Path| crate::cache_gc::test_collect(path, decode, write_whole, || true);
            assert_eq!(run(&a), Ok((0, 0)));
            fs::write(&b, encode(&[2; IDENTITY], vec![(name(1), name(2))]))?;
            assert_eq!(run(&b), Ok((0, 0)));
            assert!(path(&compute).exists() && path(&graphics).exists());
            // Even after manifest retention drops A, only the known graphics
            // name is eligible. No process-local compute set is involved.
            fs::remove_file(a)?;
            assert_eq!(run(&b), Ok((1, 0)));
            assert!(path(&compute).exists() && !path(&graphics).exists());
            fs::remove_dir_all(dir)
        }

        #[test]
        fn only_a_complete_live_union_authorizes_deletion() -> io::Result<()> {
            use std::fs;
            let dir = fixture("gc")?;
            let root = dir.join("pipelines/blobs");
            let bucket = root.join("01");
            fs::create_dir_all(&bucket)?;
            let current = manifest_path(&root, &[1; IDENTITY]);
            let other = manifest_path(&root, &[2; IDENTITY]);
            let blob = |n: u8| bucket.join(format!("{n:02x}").repeat(15));
            let key = |n| { let mut key = [n; 16]; key[0] = 1; key };
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86400);
            let make_old = |path: &Path, bytes: &[u8]| -> io::Result<()> {
                fs::write(path, bytes)?;
                File::options().write(true).open(path)?.set_modified(old)
            };
            let mut payload = b"VICBLOB1".to_vec();
            payload.extend(1u64.to_le_bytes());
            payload.extend([0; 17]);
            for i in 1..=4 {
                make_old(&blob(i), &payload)?;
            }
            fs::write(blob(5), &payload)?;
            make_old(&blob(6).with_extension("tmp"), &payload)?;
            make_old(&blob(7), b"unrelated")?;
            make_old(&blob(8).with_extension("bin"), &payload)?;
            let shaders = dir.join("shaders/ab");
            fs::create_dir_all(&shaders)?;
            let shader = |n: u8| shaders.join(format!("{n:02x}").repeat(31));
            make_old(&shader(1), b"VSH4")?;
            make_old(&shader(2), b"VSH5")?;
            make_old(&shader(3), b"VSH6")?;
            fs::write(shader(4), b"VSH4")?;
            let run = |idle| crate::cache_gc::test_collect(&current, decode, write_whole, idle);
            let idle = || true;
            assert_eq!(run(idle), Err("missing current manifest"));
            fs::write(&other, encode(&[2; IDENTITY], vec![(name(1), key(2))]))?;
            assert_eq!(run(idle), Err("missing current manifest"));
            fs::write(&current, encode(&[1; IDENTITY], vec![]))?;
            assert_eq!(run(idle), Err("empty current manifest"));
            fs::write(&current, encode(&[1; IDENTITY], vec![(name(1), key(1))]))?;
            let valid = fs::read(&other)?;
            let mut corrupt = valid.clone();
            corrupt[HEADER] ^= 1;
            fs::write(&other, corrupt)?;
            assert_eq!(run(idle), Err("invalid retained manifest"));
            fs::write(&other, valid)?;
            assert_eq!(run(|| false), Err("pipeline work resumed"));
            // A previously validated profile is the only source of proof
            // that blobs 3, 5 and 8 ever belonged to graphics pipelines.
            let old_profile = manifest_path(&root, &[3; IDENTITY]);
            fs::write(&old_profile, encode(&[3; IDENTITY], vec![
                (name(1), key(3)), (name(2), key(5)), (name(3), key(8)),
            ]))?;
            assert_eq!(run(idle), Ok((0, 1)));
            fs::remove_file(old_profile)?;
            let history = root.join("gc-graphics-v1.bin");
            let saved = fs::read(&history)?;
            let mut damaged = saved.clone();
            damaged[8] ^= 1;
            fs::write(&history, damaged)?;
            assert_eq!(run(idle), Err("damaged graphics history"));
            assert!(blob(3).exists());
            fs::write(&history, saved)?;
            assert_eq!(run(idle), Ok((2, 0)));
            assert!(blob(1).exists() && blob(2).exists() && blob(4).exists());
            assert!(!blob(3).exists() && !blob(8).with_extension("bin").exists());
            assert!(blob(5).exists() && blob(6).with_extension("tmp").exists() && blob(7).exists());
            assert!(!shader(1).exists() && shader(2).exists() && shader(3).exists() && shader(4).exists());
            assert!(current.exists() && other.exists());
            fs::remove_dir_all(dir)
        }
    }

    #[test]
    fn checkpoint_sorts_by_the_full_key_and_preserves_key_name_pairs() {
        let identity = [7; IDENTITY];
        let entries = (0..513u32).rev().map(|n| {
            let key = u128::from(n);
            (key.to_be_bytes(), (!key).to_be_bytes())
        });
        let mut bytes = snapshot(&identity, entries);
        finish_snapshot(&mut bytes);
        let decoded = decode(&bytes, &identity).unwrap();
        assert_eq!(decoded.len(), 513);
        for key in 0..513u128 {
            assert_eq!(decoded[&key.to_be_bytes()], (!key).to_be_bytes());
        }
    }

    fn parts() -> Parts {
        Parts {
            dir: b"F:/cache/pipelines/blobs".to_vec(),
            exe: [1; 32],
            translation: [2; 32],
            postfx: Strips::default(),
            diagnostics: false,
            replacements: [3; 32],
            samplers: b"title places",
            aniso16: true,
            modules: [b"d3d12.dll: C:/w/d3d12.dll".to_vec(), b"D3D12Core.dll: not loaded".to_vec()],
            env: vec![(b"JACKDANIELS_X".to_vec(), b"1".to_vec())],
        }
    }

    #[test]
    fn a_host_float_mode_changes_the_translation_identity() {
        let settings = jackdaniels_shader::emit::effective_settings();
        let with_bits = |bits| {
            let mut copy = settings.clone();
            copy.float_bits = bits;
            translation_settings_for(&copy)
        };
        assert_ne!(with_bits(0), with_bits(1));
        assert_ne!(with_bits(1), with_bits(0b111));
        assert_eq!(with_bits(0b101), with_bits(0b101));
    }

    #[test]
    fn every_part_changes_the_identity() {
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 17] = [
            ("dir", |p| p.dir.push(b'2')),
            ("exe", |p| p.exe[31] ^= 1),
            ("translation settings", |p| p.translation[0] ^= 1),
            ("depth of field left out", |p| p.postfx.dof = true),
            ("vignette left out", |p| p.postfx.vignette = true),
            ("dark edges left out", |p| p.postfx.gradient = true),
            ("heat haze left out", |p| p.postfx.heat_haze = true),
            ("diagnostics", |p| p.diagnostics = true),
            ("replacements", |p| p.replacements[5] ^= 1),
            ("samplers refused", |p| p.samplers = b"this run's places"),
            ("samplers unordered", |p| p.samplers = b"unordered"),
            ("the title's own anisotropy", |p| p.aniso16 = false),
            ("d3d12", |p| p.modules[0].push(b'!')),
            ("d3d12core", |p| p.modules[1] = b"D3D12Core.dll: C:/w/D3D12Core.dll".to_vec()),
            ("env value", |p| p.env[0].1 = b"2".to_vec()),
            ("env added", |p| p.env.push((b"VKD3D_CONFIG".to_vec(), b"fault".to_vec()))),
            ("env split", |p| p.env[0] = (b"JACKDANIELS_X1".to_vec(), Vec::new())),
        ];
        let base = parts().identity();
        assert_eq!(base, parts().identity(), "deterministic");
        let mut seen = std::collections::HashSet::from([base]);
        for (name, flip) in flips {
            let mut p = parts();
            flip(&mut p);
            assert!(seen.insert(p.identity()), "{name} did not change the identity");
        }
    }

    #[test]
    fn clamp_hoist_and_unified_bind_do_not_key_shader_or_pipeline_settings() {
        for name in ["JACKDANIELS_CLAMP_HOIST", "JACKDANIELS_BIND_UNIFIED"] {
            for value in ["0", "1"] {
                assert!(blob_env([(OsString::from(name), OsString::from(value))].into_iter()).is_empty());
            }
        }
    }

    #[test]
    fn the_environment_leaves_out_runtime_knobs() {
        let vars = [
            "JACKDANIELS_LOADED_DETILE", "JACKDANIELS_SDL", "JACKDANIELS_HDR_PAPER_WHITE", "JACKDANIELS_HDR_MAX_NITS",
            "JACKDANIELS_UPLOAD_ARENA_SHARED", "JACKDANIELS_UPLOAD_ARENA_AHEAD", "JACKDANIELS_HEAP_GROW_ONE", "JACKDANIELS_UPLOAD_HEAP_RETAIN",
            "JACKDANIELS_ASYNC_RESIDENT", "JACKDANIELS_MIPS_READ_POOL", "JACKDANIELS_TEXTURE_ALLOC_INFO_CACHE", "JACKDANIELS_TEXHEAP_FAST_SEARCH",
            "JACKDANIELS_GEOMETRY_CHUNK_MB", "JACKDANIELS_GEOMETRY_FULLEST_FIRST",
            "JACKDANIELS_FED_DIRECT", "JACKDANIELS_RT_TRANSIENT_POOL",
            "JACKDANIELS_RT_COMPACT_SEGREGATE", "JACKDANIELS_RT_SCOPED_BARRIERS", "JACKDANIELS_GUARD_RT_DISPATCH",
            "JACKDANIELS_RT_PREBUILD_MEMO", "JACKDANIELS_RT_SERIAL_BUILDS", "JACKDANIELS_RT_BUILD_LOG", "JACKDANIELS_INDIRECT_ADAPTIVE_SPLIT", "JACKDANIELS_CLAMP_HOIST",
            "JACKDANIELS_TEXTURE_ASYNC_UPLOAD", "JACKDANIELS_CARD_PRELUDE", "JACKDANIELS_BIND_UNIFIED",
            "JACKDANIELS_SAFECOPY_SSE2_CUTOFF", "JACKDANIELS_DSTORAGE_STARVATION_GUARD", "JACKDANIELS_OPUS_AVX2_SILK", "JACKDANIELS_HOT_FLAGS_CACHE",
            "JACKDANIELS_THIN_BOOST_CAP_STREAMING", "JACKDANIELS_THIN_STEAL_SMALLEST", "JACKDANIELS_THIN_PREFIX_FLUSH",
            "JACKDANIELS_STAGE_QUICK_META", "JACKDANIELS_COPY_SIMPLE_FAST_WRITE", "JACKDANIELS_COMPACT_TRANSIENT_CACHE",
            "JACKDANIELS_EVIDENCE_TELEMETRY", "JACKDANIELS_EVIDENCE_INVENTORY", "JACKDANIELS_EVIDENCE_TEST_SOURCE_FALLBACK",
            "JACKDANIELS_CARD_HEAP_MB", "JACKDANIELS_TEX_BLOCK_MB", "JACKDANIELS_COMPACT_TIMING", "JACKDANIELS_COMPACT_TEXTURES",
            "JACKDANIELS_PREPARE_FORCE_PIPELINES", "JACKDANIELS_WEATHER",
            "JACKDANIELS_PRELOAD", "JACKDANIELS_PRELOAD_FLUSH_S", "JACKDANIELS_KEEP_GRAPHICS_PIPELINES", "JACKDANIELS_KEEP_DRAWN_PIPELINES",
            "JACKDANIELS_KEEP_WORLD_LOAD", "JACKDANIELS_QUAD_PREWARM", "JACKDANIELS_QUAD_VARIANT_WAIT", "JACKDANIELS_PIPELINE_BLOBS_MEMORY_MB",
            "JACKDANIELS_PIPELINE_WAIT_MS", "JACKDANIELS_PIPELINE_HOLD_PRIORITY", "JACKDANIELS_WORKER_STACK_MB", "JACKDANIELS_LOG",
            "JACKDANIELS_LOG_FILE", "JACKDANIELS_CARD_TIMES", "JACKDANIELS_WARM_MANIFEST", "JACKDANIELS_HIDE_PIPELINE_BANNER",
            "JACKDANIELS_LOG_HITCH_DETAIL",
            "JACKDANIELS_GAME_LANGUAGE", "JACKDANIELS_WEATHER_FIX", "JACKDANIELS_RAIN_FIX", "JACKDANIELS_VSYNC", "JACKDANIELS_NO_TEARING", "jackdaniels_log", "PATH", "JACKDANIELSX",
            "JACKDANIELS_SHADER_REPLACE", "VKD3D_CONFIG", "JACKDANIELS_PRELOADX", "JackDaniels_Pipeline_Blobs",
        ];
        let env = blob_env(vars.iter().rev().map(|k| (OsString::from(k), OsString::from("v"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(names, [&b"JACKDANIELS_PRELOADX"[..], b"JACKDANIELS_SHADER_REPLACE", b"JackDaniels_Pipeline_Blobs", b"VKD3D_CONFIG"]);
    }

    #[test]
    fn view_stripes_only_changes_runtime_locking() {
        let base = parts();
        let with = |key: &str, value: &str| {
            let mut changed = base.clone();
            changed.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            changed.identity()
        };
        let absent = base.identity();
        assert_eq!(with("JACKDANIELS_VIEW_STRIPES", "0"), absent);
        assert_eq!(with("JACKDANIELS_VIEW_STRIPES", "1"), absent);
        assert_eq!(with("JackDaniels_View_Stripes", "1"), absent);
        assert_ne!(with("JACKDANIELS_VIEW_STRIPES_EXTRA", "1"), absent);
    }

    #[test]
    fn runtime_changes_reuse_entries_but_description_inputs_do_not() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        let with = |key: &str| {
            let mut changed = base.clone();
            changed.env.extend(blob_env([(OsString::from(key), OsString::from("1"))].into_iter()));
            decode(&bytes, &changed.identity())
        };
        for key in [
            "JACKDANIELS_LOADED_DETILE", "JACKDANIELS_SDL", "JACKDANIELS_HDR_PAPER_WHITE", "JACKDANIELS_HDR_MAX_NITS", "JACKDANIELS_HDR_REFRESH",
            "JACKDANIELS_NO_TEARING", "JACKDANIELS_NO_LETTERBOX", "JACKDANIELS_PERF_OVERLAY", "JACKDANIELS_PANEL_SCALE", "JACKDANIELS_PANEL_KEY", "JACKDANIELS_COLOR_FILTER", "JACKDANIELS_OVERLAY_THEME", "JACKDANIELS_DLSS_PRESET", "JACKDANIELS_RR_PRESET",
            "JACKDANIELS_FG_SPIN_US", "JACKDANIELS_XESS_FG", "JackDaniels_Input_Script", "JACKDANIELS_PROMPTS", "JACKDANIELS_MNK_BINDINGS", "JACKDANIELS_DS_TRIGGERS",
            "JACKDANIELS_DS_TRIGGER_STRENGTH", "JACKDANIELS_DS_TRIGGER_RUMBLE", "JACKDANIELS_DS_HAPTICS", "JACKDANIELS_DS_LIGHTBAR",
            "JACKDANIELS_DS_TOUCHPAD", "JACKDANIELS_DS_SDL", "JACKDANIELS_OWNED", "JACKDANIELS_DSTORAGE_CACHE_GB", "JACKDANIELS_DSTORAGE_PRIORITY",
            "JACKDANIELS_DSTORAGE_WORKERS", "JACKDANIELS_DSTORAGE_BARRIER_PRIO", "JACKDANIELS_DSTORAGE_LAND_PROTECT",
            "JACKDANIELS_DSTORAGE_TOPOLOGY_V2",
            "JACKDANIELS_DSTORAGE_ZLIB_ROTATE",
            "JACKDANIELS_FRAME_BATCH_POOL",
            "JACKDANIELS_FRAME_BATCH_RECOVERY",
            "JACKDANIELS_SUBRENDER_WORKERS", "JACKDANIELS_ADAPTIVE_MIP_LIMITS",
            "JACKDANIELS_ASYNC_COMPUTE", "JACKDANIELS_HOST_RAM_FLOOR_MB", "JACKDANIELS_RECORD_PRIORITY", "JACKDANIELS_TEXTURE_AT_CACHE",
            "JACKDANIELS_PRIORITY_BOOST", "JACKDANIELS_TITLE_PRIORITY_MAX", "JACKDANIELS_CORES", "JACKDANIELS_AUDIO_CORES", "JACKDANIELS_AUDIO_LOGICAL_CAP",
            "JACKDANIELS_AUDIO_BUFFER_MS", "JACKDANIELS_AUDIO_MMCSS", "JACKDANIELS_AUDIO_TIMING",
            "JACKDANIELS_MIXER_CADENCE", "JACKDANIELS_PIPELINE_RECOVERY", "JACKDANIELS_RAIN_FIX",
            "JACKDANIELS_PIPELINE_WORKERS", "JACKDANIELS_IN_WORLD_PIPELINE_WORKERS", "JACKDANIELS_PRELOAD_THREADS", "JACKDANIELS_PRELOAD_CPU",
            "JACKDANIELS_CONTROLS", "JACKDANIELS_NV_COMPILER_PRIO", "JACKDANIELS_LAZY_PIPELINES", "JACKDANIELS_LAZY_DRAWN_REPLAY",
            "JACKDANIELS_CUT_PSO_PRELOAD", "JACKDANIELS_WARM_SIBLINGS",
            "JACKDANIELS_DATA_DIR", "JACKDANIELS_TILES_AFTER_COPIES", "JACKDANIELS_COMPILER_GUARD", "JACKDANIELS_AMD_FAST_FP",
            "JACKDANIELS_SHADOW_SLABS", "JACKDANIELS_COPY_SLAB", "JACKDANIELS_DEFER_LISTS", "JACKDANIELS_ALLOCATOR_RESETS",
            "JACKDANIELS_DLSS_MASK_COMBINE", "JACKDANIELS_KEPT_HOLES_CREDIT",
            "JACKDANIELS_RESET_TARGET_VIEWS", "JACKDANIELS_DLSS_BIAS_MASK", "JACKDANIELS_ALIAS_SHARE", "JACKDANIELS_ALIAS_OWN", "JACKDANIELS_ALIAS_WHOLE", "JACKDANIELS_ALIAS_SHARE_MIN",
            "JACKDANIELS_PLACED_DROP_EVICT",
            "JACKDANIELS_RR_MENU_PLAIN",
            "JACKDANIELS_RESIDENCY_ALIAS_POOL", "JACKDANIELS_RESIDENCY_IDLE_LOW",
            "JACKDANIELS_POOL_PACK", "JACKDANIELS_UHD_PACK", "JACKDANIELS_SWAP_BUFFERS", "JACKDANIELS_BUFFER_SEQ_ISOLATE", "JACKDANIELS_PLACED_UNMAP_EVICT",
            "JACKDANIELS_THIN_STREAM_YIELD", "JACKDANIELS_THIN_THREADS", "JACKDANIELS_THIN_EARLY_PRIORITY", "JACKDANIELS_THIN_LARGEST_FIRST", "JACKDANIELS_THIN_TRACE_MS",
            "JACKDANIELS_DRIVER_CACHE_TRIM", "JACKDANIELS_DRIVER_CACHE_WARM", "JACKDANIELS_KEEP_MIN_FREE_MB", "JACKDANIELS_INFLATE_CACHE_MB", "JACKDANIELS_INFLATE_STATS", "JACKDANIELS_ARENA_KEEP",
            "JACKDANIELS_CAPTURE", "JACKDANIELS_CAPTURE_FULLRES", "JACKDANIELS_CAPTURE_WORLD", "JACKDANIELS_CAPTURE_WORLD_EVERY",
            "JACKDANIELS_CAPTURE_FRAMES",
            "JACKDANIELS_REPLAY_CAPTURE", "JACKDANIELS_REPLAY_AFTER", "JACKDANIELS_REPLAY_LIVE", "JACKDANIELS_REPLAY_UNPACED",
            "JACKDANIELS_TABLE_REPLAY_CAPTURE", "JACKDANIELS_TABLE_REPLAY_AFTER",
            "JACKDANIELS_RR_RAW", "JACKDANIELS_RR_IN_ORDER", "JACKDANIELS_RR_HOLD_FRAMES", "JACKDANIELS_RR_RAW_KEEP", "JACKDANIELS_RR_RAW_SPECMV",
            "JACKDANIELS_RR_RAW_WORDS", "JACKDANIELS_RR_RAW_FAULT",
            "JACKDANIELS_RR_FRESH_FRAMES", "JACKDANIELS_PSO_BIND_TRACE_US", "JACKDANIELS_PSO_PREBIND", "JACKDANIELS_PSO_FIRST_BIND_LOCK",
            "JACKDANIELS_UW_MAP", "JACKDANIELS_FRAME_RATE", "JACKDANIELS_FRAME_PACING", "JACKDANIELS_FRAME_CATCH_UP", "JACKDANIELS_FLIP_REBASE", "JACKDANIELS_PRESENT_GATE", "JACKDANIELS_PRESENT_MAX_INFLIGHT",
            "JACKDANIELS_SL_PRELOAD", "JACKDANIELS_SWAPCHAIN_BUFFERS", "JACKDANIELS_MEM_LOG", "JACKDANIELS_LOG_FILE",
            "JACKDANIELS_TRANSITION_RUNS", "JACKDANIELS_COALESCE_LIST_BARRIERS",
            "JACKDANIELS_SHARPENING", "JACKDANIELS_SHARPENER", "JACKDANIELS_SHARPEN_RCAS_TILE",
            "JACKDANIELS_DLSS_PATH", "JACKDANIELS_FSR_PATH", "JACKDANIELS_XESS_PATH",
            "JACKDANIELS_DLSS_INT8_DIR", "JACKDANIELS_STREAMLINE_DIR", "JACKDANIELS_DUALSENSE",
            "JACKDANIELS_STRIPED_SWEEP", "JACKDANIELS_UPLOAD_TAILS",
            "JACKDANIELS_CLEAN_EXIT", "JACKDANIELS_CLEAN_EXIT_TIMEOUT_MS",
            "JACKDANIELS_DISABLE_ECOQOS", "JACKDANIELS_PROMOTED_STAGE_CACHE", "JACKDANIELS_VIEW_CACHE_HOST_KEY",
            "JACKDANIELS_HEAP_PASS_DEFER_WAIT", "JACKDANIELS_ENTRY_BUSY_DIRECT", "JACKDANIELS_HEAP_SCATTER", "JACKDANIELS_HEAP_GAP",
            "JACKDANIELS_COMPUTE_RUN",
            "JACKDANIELS_WINE_STATIC_SAMPLER_ORDER", "JACKDANIELS_WINE_RESERVED_PAGES",
            "JACKDANIELS_PRELUDE_UPLOADS", "JACKDANIELS_COPY_QUEUE_PARALLEL", "JACKDANIELS_HEAP_DIRECT", "JACKDANIELS_HEAP_DIRECT_SHARDED",
            "JACKDANIELS_ASYNC_PRELUDE_SPLIT", "JACKDANIELS_CARD_CLOCK",
            "JACKDANIELS_DSTORAGE_ZLIB_RECLAIM",
            "JACKDANIELS_DSTORAGE_STORE_ZLIB", "JACKDANIELS_DSTORAGE_ZLIB_CAP_MB", "JACKDANIELS_INFLATE", "JACKDANIELS_DSTORAGE_CACHE_CHECK",
            "JACKDANIELS_CARRY_STREAM_ISOLATE",
            "JACKDANIELS_DEPTH_READ_STICKY",
            "JACKDANIELS_STAGED_MEMO", "JACKDANIELS_TRANSIENT_TABLE_CACHE", "JACKDANIELS_BUNDLE_RECORD_CACHE", "JACKDANIELS_DSP_SIMD", "JACKDANIELS_COALESCE_MIXED_BARRIERS",
            "JACKDANIELS_TEXEVENT_THREADS", "JACKDANIELS_XMA_SIMD",
            "JACKDANIELS_SUBRENDER_LPT", "JACKDANIELS_SUBRENDER_FAST_POP", "JACKDANIELS_SUBRENDER_A2_FIRST",
            "JACKDANIELS_SUBRENDER_BOOST_PRIORITY", "JACKDANIELS_SUBRENDER_SKIP_YIELD", "JACKDANIELS_SUBRENDER_DEFER_WAKE",
            "JACKDANIELS_LPT_HOIST_DEP", "JACKDANIELS_LPT_DYNAMIC_POP",
            "JACKDANIELS_LIGHTING_SPLIT", "JACKDANIELS_LIGHTING_SPLIT_3WAY", "JACKDANIELS_LIGHTING_SPLIT_4WAY",
            "JACKDANIELS_LIGHTING_3WAY_SYNC", "JACKDANIELS_LIGHTING_A1_SYNC", "JACKDANIELS_LIGHTING_BOOST", "JACKDANIELS_LIGHTING_PROF",
            "JACKDANIELS_P11_SPLIT", "JACKDANIELS_RT_PHASE_BOOST",
            "JACKDANIELS_SEND_AS_PREPARED", "JACKDANIELS_SEND_AS_PREPARED_PARTS", "JACKDANIELS_SEND_AS_PREPARED_MIN_WEIGHT",
            "JACKDANIELS_SEND_AS_PREPARED_MAX_INFLIGHT",
            "JACKDANIELS_SL_REFLEX_LIMIT", "JACKDANIELS_SL_REFLEX_MARKERS_OPT", "JACKDANIELS_SL_REFLEX_SLEEP",
            "JACKDANIELS_D3D12_BG_MODE", "JACKDANIELS_D3D12_DRED", "JACKDANIELS_REFLEX_WITH_XEFG", "JACKDANIELS_REFLEX_CPU_SLEEP",
        ] {
            let entries = with(key).unwrap_or_else(|| panic!("{key} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
        for key in [
            "JACKDANIELS_INPUT_SCRIPT_2", "JACKDANIELS_DS_UNKNOWN", "JACKDANIELS_MIP_BIAS", "JACKDANIELS_SHADER_REPLACE", "JACKDANIELS_DLSS_INT8",
            "JACKDANIELS_MODS_DIR", "JACKDANIELS_MODS_DIR_ONLY", "JACKDANIELS_NO_MODS", "JACKDANIELS_MNK",
            "JACKDANIELS_CAPTURE_UNKNOWN", "JACKDANIELS_CAPTURE_WORLD_UNKNOWN", "JACKDANIELS_CAPTUREX",
            "JACKDANIELS_REPLAY_UNKNOWN", "JACKDANIELS_TABLE_REPLAY_UNKNOWN",
            "JACKDANIELS_FSR_PATH_EXTRA", "JACKDANIELS_STREAMLINE_DIR_EXTRA", "JACKDANIELS_DUALSENSE_UNKNOWN",
            "JACKDANIELS_MIXER_CADENCE_UNKNOWN", "JACKDANIELS_PIPELINE_RECOVERY_UNKNOWN",
            "JACKDANIELS_UW_MAP_UNKNOWN", "JACKDANIELS_FG_SPIN_US_EXTRA", "JACKDANIELS_FRAME_RATE_UNKNOWN", "JACKDANIELS_FRAME_PACING_UNKNOWN", "JACKDANIELS_PRESENT_GATE_UNKNOWN", "JACKDANIELS_MEM_LOG_UNKNOWN",
            "JACKDANIELS_SEND_AS_PREPARED_UNKNOWN",
            "JACKDANIELS_MFG_UNLOCKER", "JACKDANIELS_RT", "JACKDANIELS_AMD_GLASS_PREPASS", "VKD3D_CONFIG",
        ] {
            assert!(with(key).is_none(), "{key} must stay in the identity");
        }
    }

    #[test]
    fn runtime_switches_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "JACKDANIELS_CACHE_GC", "JACKDANIELS_CACHE_GC_GRACE_DAYS",
            "JACKDANIELS_D3D12_DRED",
            "JACKDANIELS_MESH_DRAIN",
            "JACKDANIELS_THROTTLE_NV_COMPILER",
            "JACKDANIELS_TEXEVENTS_DEFER_BLOCKED",
            "JACKDANIELS_TEXEVENTS_WAIT_LOG",
            "JACKDANIELS_DSTORAGE_WORKERS", "JACKDANIELS_INFLATE",
            "JACKDANIELS_DSTORAGE_BARRIER_PRIO", "JACKDANIELS_DSTORAGE_LAND_PROTECT",
            "JACKDANIELS_DSTORAGE_TOPOLOGY_V2",
            "JACKDANIELS_DSTORAGE_ZLIB_ROTATE",
            "JACKDANIELS_FRAME_BATCH_POOL",
            "JACKDANIELS_FRAME_BATCH_RECOVERY",
            "JACKDANIELS_SNAPSHOT_WIPE", "JACKDANIELS_SNAPSHOT_SCATTER",
            "JACKDANIELS_INSTANCE_LIST_GUARD", "JACKDANIELS_WINDOW_FENCE", "JACKDANIELS_RECORD_POOL", "JACKDANIELS_NR_DIRECT_LEGACY",
            "JACKDANIELS_LIGHTING_SPLIT", "JACKDANIELS_P11_SPLIT", "JACKDANIELS_FRAME_CATCH_UP", "JACKDANIELS_PSO_FIRST_BIND_LOCK",
            "JACKDANIELS_DISPLAY", "JACKDANIELS_WINDOW_MEMORY",
            "JACKDANIELS_PANEL_POSITION", "JACKDANIELS_MENU_SCALE", "JACKDANIELS_OVERLAY_OPACITY",
            "JACKDANIELS_FRAME_PACING", "JACKDANIELS_PSO_ACTIVITY",
            "JACKDANIELS_FRAME_WAITABLE_TIMER", "JACKDANIELS_PRESENT_GATE",
            "JACKDANIELS_FRAME_FLIP_CAP_ONLY",
            "JACKDANIELS_SAFECOPY_COMPACT",
            "JACKDANIELS_DESCRIPTOR_SINGLE_PASS",
            "JACKDANIELS_DESC_READ_YIELD",
            "JACKDANIELS_TRANSIENT_SKIP_RETIRED",
            "JACKDANIELS_DESCRIPTOR_COARSE_STRIPES",
            "JACKDANIELS_TRANSIENT_KEEP_ON_STREAM",
            "JACKDANIELS_STAND_PREFETCH",
            "JACKDANIELS_PROMOTED_CONTENT_REPLAY",
            "JACKDANIELS_SUBRENDER_WAVE_BOOST",
            "JACKDANIELS_SUBRENDER_TARGETED_WAKE",
            "JACKDANIELS_SUBRENDER_LATE_PRODUCER",
        ] {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            for spelling in [key.to_owned(), key.replace("JACKDANIELS_", "JackDaniels_")] {
                assert!(!affects_blobs(OsStr::new(&spelling)));
                assert!(affects_blobs(OsStr::new(&format!("{spelling}_EXTRA"))));
                for value in ["0", "off", "false", "no", "1"] {
                    let mut changed = base.clone();
                    changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                    assert_eq!(base.identity(), changed.identity());
                    assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
                }
            }
        }
        assert!(affects_blobs(OsStr::new("JACKDANIELS_MFG_UNLOCKER")));
    }

    #[test]
    fn list_scheduling_switches_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "JACKDANIELS_THIN_CAP_16T",
            "JACKDANIELS_STREAM_SCORE",
            "JACKDANIELS_DSTORAGE_SHIELD",
            "JACKDANIELS_STREAM_SPEED_RULE",
            "JACKDANIELS_THIN_ADAPTIVE_SHED",
            "JACKDANIELS_THIN_TAIL_BOOST",
            "JACKDANIELS_THIN_PRIORITY_HOLD", "JACKDANIELS_THIN_SPIN_US", "JACKDANIELS_THIN_BACKGROUND_MAX",
            "JACKDANIELS_THIN_BACKGROUND_PHASE", "JACKDANIELS_THIN_EARLY_LARGE", "JACKDANIELS_SUBMIT_AHEAD_TRANSLATE",
        ] {
            assert!(RUNTIME_ONLY.contains(&key));
            assert!(!affects_blobs(OsStr::new(key)));
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))));
            for value in ["0", "off", "false", "no", "1", "4", "50", "title", "soft", "force"] {
                let mut changed = base.clone();
                changed.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
                assert_eq!(base.identity(), changed.identity());
                assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
            }
        }
    }

    #[test]
    fn nonrt_vram_switches_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "JACKDANIELS_PLACE_MOVE", "JACKDANIELS_COPY_ADMIT_RESERVE_MB", "JACKDANIELS_COPY_SLAB_BUDGET", "JACKDANIELS_COPY_SLAB_BINS", "JACKDANIELS_COPY_SLAB_REUSE",
            "JACKDANIELS_BIND_SPARE_TRIM", "JACKDANIELS_IDLE_INDIRECT_CAP_MB",
            "JACKDANIELS_ASYNC_CLOSE", "JACKDANIELS_CBV_SCRATCH_REUSE", "JACKDANIELS_SECONDARY_MIP_BIAS", "JACKDANIELS_ANISO_16", "JACKDANIELS_FULL_REFLECTIONS",
        ] {
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))));
            for spelling in [key.to_owned(), key.to_ascii_lowercase()] {
                assert!(!affects_blobs(OsStr::new(&spelling)));
                for value in ["0", "1", "auto", "dry", "16", "768", "sharp", "soft", "off"] {
                    let mut changed = base.clone();
                    changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                    assert_eq!(base.identity(), changed.identity());
                    assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
                }
            }
        }
    }

    #[test]
    fn rt_memory_settings_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "JACKDANIELS_RT_COMPACT_PREBUILT", "JACKDANIELS_RT_COMPACT_MOST", "JACKDANIELS_RT_SLAB_HEAPS", "JACKDANIELS_RT_FULL_TLAS",
            "JACKDANIELS_RT_ORDER_POSITION_COPIES", "JACKDANIELS_RT_MAX_BATCH", "JACKDANIELS_RT_STAGE_POST_BUILD",
        ] {
            assert!(!affects_blobs(OsStr::new(key)));
            for value in ["0", "1", "256"] {
                let mut changed = base.clone();
                changed.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
                assert_eq!(base.identity(), changed.identity());
                assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
            }
        }
    }

    /// The same copies on one queue or the other (`all` included), and
    /// whether the host's copy queue is taken to run beside its graphics
    /// queue: neither changes a shader or a pipeline.
    #[test]
    fn prelude_uploads_switch_preserves_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, values) in
            [("JACKDANIELS_PRELUDE_UPLOADS", ["0", "1", "off", "on", "all"]), ("JACKDANIELS_COPY_QUEUE_PARALLEL", ["0", "1", "", "x", "all"])]
        {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))), "{key}");
            for spelling in [key.to_owned(), key.to_ascii_lowercase()] {
                assert!(!affects_blobs(OsStr::new(&spelling)), "{spelling}");
                for value in values {
                    let mut changed = base.clone();
                    changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                    assert_eq!(base.identity(), changed.identity(), "{spelling}={value}");
                    assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
                }
            }
        }
    }

    /// Title recordings that share host lists record the same commands with the
    /// same shaders and pipelines: the switch and its sizes leave every blob's
    /// name and the manifest's identity alone, so turning it on or off is no
    /// cold start.
    #[test]
    fn carrier_switches_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, values) in [
            ("JACKDANIELS_CARRIERS", ["0", "1", "off", "on"]),
            ("JACKDANIELS_CARRIER_SMALL_WORDS", ["0", "256", "384", "512"]),
            ("JACKDANIELS_CARRIER_MAX_WORDS", ["384", "4096", "8192", "65536"]),
            ("JACKDANIELS_CARRIER_MAX_SEGMENTS", ["1", "8", "32", "64"]),
            ("JACKDANIELS_CARRIER_RUN_WORDS", ["1", "768", "1536", "4096"]),
        ] {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            // (Only the names listed: another that begins the same is not excused.)
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))), "{key}");
            for spelling in [key.to_owned(), key.to_ascii_lowercase()] {
                assert!(!affects_blobs(OsStr::new(&spelling)), "{spelling}");
                for value in values {
                    let mut changed = base.clone();
                    changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                    assert_eq!(base.identity(), changed.identity(), "{spelling}={value}");
                    assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
                }
            }
        }
    }

    #[test]
    fn heap_direct_sharded_switch_preserves_blob_and_manifest_identity() {
        let key = "JACKDANIELS_HEAP_DIRECT_SHARDED";
        assert!(RUNTIME_ONLY.contains(&key));
        assert!(!affects_blobs(OsStr::new(key)));
        assert!(affects_blobs(OsStr::new("JACKDANIELS_HEAP_DIRECT_SHARDED_EXTRA")));
        let base = parts();
        for value in ["0", "1", "off"] {
            let mut changed = base.clone();
            changed.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            assert_eq!(base.identity(), changed.identity());
        }
    }

    /// Which thread copies title bytes when, and whether a cache write-back
    /// runs: the same bytes reach the same buffers, and no shader or
    /// pipeline follows from any of them.
    #[test]
    fn title_copy_switches_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in
            ["JACKDANIELS_SKIP_TITLE_CLWB", "JACKDANIELS_UNLOCK_COPY_OFFLOCK", "JACKDANIELS_UNLOCK_SKIP_UNCHANGED", "JACKDANIELS_PIECES_READ_IN_PLACE"]
        {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            // (Only the names listed: another that begins the same is not excused.)
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))), "{key}");
            for spelling in [key.to_owned(), key.to_ascii_lowercase()] {
                assert!(!affects_blobs(OsStr::new(&spelling)), "{spelling}");
                for value in ["0", "1", "off", "on", ""] {
                    let mut changed = base.clone();
                    changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                    assert_eq!(base.identity(), changed.identity(), "{spelling}={value}");
                    assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
                }
            }
        }
    }

    #[test]
    fn stream_keep_commit_switch_preserves_blob_and_manifest_identity() {
        let key = "JACKDANIELS_STREAM_KEEP_COMMIT";
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        assert!(RUNTIME_ONLY.contains(&key));
        assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))));
        for spelling in [key.to_owned(), key.to_ascii_lowercase()] {
            assert!(!affects_blobs(OsStr::new(&spelling)), "{spelling}");
            for value in ["0", "1", "off"] {
                let mut changed = base.clone();
                changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                assert_eq!(base.identity(), changed.identity(), "{spelling}={value}");
                assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
            }
        }
    }

    #[test]
    fn controller_switches_preserve_blob_and_manifest_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "JACKDANIELS_PROMPTS_LIVE_SYMBOLS", "JACKDANIELS_DS_SPEAKER", "JACKDANIELS_DS_SPEAKER_GAIN_DB", "JACKDANIELS_DS_BT_HAPTICS",
            "JACKDANIELS_DS_BT_BUFFER", "JACKDANIELS_DS_LINK", "JACKDANIELS_DS_GAME_AUDIO",
        ] {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))), "{key}_EXTRA");
            for value in ["0", "1", "both", "bluetooth", "-6"] {
                let mut changed = base.clone();
                changed.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
                assert_eq!(base.identity(), changed.identity(), "{key}={value}");
                assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
            }
        }
    }

    #[test]
    fn view_age_and_rtas_copy_barrier_preserve_the_warm_manifest() {
        for name in ["JACKDANIELS_VIEW_AGE", "JACKDANIELS_RTAS_COPY_BARRIER"] {
            assert!(RUNTIME_ONLY.contains(&name));
            assert!(!affects_blobs(OsStr::new(name)));
        }
    }

    #[test]
    fn swap_chain_submission_rt_and_turn_switches_preserve_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in ["JACKDANIELS_SL_BUFFERS", "JACKDANIELS_COALESCE_SENDS", "JACKDANIELS_DROP_UNBUILT_RT", "JACKDANIELS_TURN_LIMIT"] {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            assert!(affects_blobs(OsStr::new(&format!("{key}_EXTRA"))), "{key}_EXTRA");
            for spelling in [key.to_owned(), key.to_ascii_lowercase()] {
                assert!(!affects_blobs(OsStr::new(&spelling)), "{spelling}");
                for value in ["0", "1", "3", "off"] {
                    let mut changed = base.clone();
                    changed.env.extend(blob_env([(OsString::from(&spelling), OsString::from(value))].into_iter()));
                    assert_eq!(base.identity(), changed.identity(), "{spelling}={value}");
                    assert_eq!(decode(&bytes, &changed.identity()).unwrap().get(&name(1)), Some(&name(2)));
                }
            }
        }
    }

    #[test]
    fn worker_counts_preserve_the_warm_manifest() {
        // A warm start adds workers unless one of the first three asks for a
        // count. Asking must not itself make the next start a cold one.
        for name in [
            "JACKDANIELS_PIPELINE_WORKERS", "JACKDANIELS_PRELOAD_THREADS", "JACKDANIELS_PRELOAD_CPU",
            "JACKDANIELS_IN_WORLD_PIPELINE_WORKERS", "JACKDANIELS_PIPELINE_RECOVERY",
        ] {
            assert!(!affects_blobs(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn inline_compute_only_changes_warm_identity_when_enabled() {
        for name in ["JACKDANIELS_INLINE_COMPUTE_V2", "JACKDANIELS_INLINE_GRAPHICS_BIND"] {
            let env = |v: &str| blob_env([(OsString::from(name), OsString::from(v))].into_iter());
            assert!(env("0").is_empty() && env("off").is_empty());
            assert_eq!(env("1").len(), 1);
        }
        let env = |v: &str| blob_env([(OsString::from("JACKDANIELS_INLINE_COMPUTE_BIND"), OsString::from(v))].into_iter());
        assert!(env("0").is_empty());
        assert!(env("off").is_empty());
        assert_ne!(env("1"), env("0"));
        assert!(!RUNTIME_ONLY.contains(&"JACKDANIELS_INLINE_COMPUTE_BIND"));
    }

    #[test]
    fn runtime_knobs_never_name_a_description_input() {
        let inputs = jackdaniels_shader::SWITCHES
            .iter()
            .chain(jackdaniels_shader::emit::key::LATER_SWITCHES)
            .copied()
            .filter(|&name| name != "JACKDANIELS_AMD_FAST_FP")
            .chain(["JACKDANIELS_SHADER_REPLACE", "JACKDANIELS_PIPELINE_BLOBS"]);
        for input in inputs {
            assert!(affects_blobs(OsStr::new(input)), "{input} is left out of the identity");
            assert!(!RUNTIME_ONLY.contains(&input), "{input} is listed as runtime-only");
        }
        for knob in RUNTIME_ONLY {
            assert!(!affects_blobs(OsStr::new(knob)), "{knob}");
        }
    }

    fn name(n: u8) -> [u8; 16] {
        [n; 16]
    }

    fn fixture(label: &str) -> io::Result<PathBuf> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("jackdaniels-manifest-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir)?;
        Ok(dir)
    }

    #[test]
    fn shared_blob_directory_keeps_both_identities_across_a_b_a() -> io::Result<()> {
        let dir = fixture("shared")?;
        let identity = |mods: &str| {
            let mut p = parts();
            p.env = blob_env([(OsString::from("JACKDANIELS_MODS_DIR"), OsString::from(mods))].into_iter());
            p.identity()
        };
        let a = identity("mods/a");
        let b = identity("mods/b");
        assert_ne!(a, b);
        for (id, blob) in [(a, name(2)), (b, name(3))] {
            let (loaded, _) = load_from(&dir, id, Mode::On);
            assert!(state(&loaded).entries.is_empty());
            assert!(flush_loaded(&loaded).is_none());
            *state(&loaded) = State { entries: Entries::from([(name(1), blob)]), dirty: true };
            assert_eq!(flush_loaded(&loaded).unwrap()?, 1);
        }
        for (id, blob) in [(a, name(2)), (b, name(3))] {
            let (loaded, _) = load_from(&dir, id, Mode::On);
            let listed = state(&loaded).entries.get(&name(1)).copied();
            assert_eq!(listed, Some(blob));
            assert_eq!(warm_decision(loaded.mode, true, listed.is_some(), false), Warm::Normal);
            assert_eq!(warm_decision(loaded.mode, true, listed.is_some(), true), Warm::Skip);
            assert!(flush_loaded(&loaded).is_none());
        }
        assert_eq!(std::fs::read_dir(&dir)?.count(), 2);
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn v1_is_never_imported_or_overwritten_even_when_publication_retries() -> io::Result<()> {
        let dir = fixture("rollback")?;
        let identity = parts().identity();
        let hex = blake3::Hash::from_bytes(identity).to_hex();
        let v1_paths = [dir.join("warm-manifest-v1.bin"), dir.join(format!("warm-manifest-v1-{hex}.bin"))];
        let mut v1 = b"VICMAN01".to_vec();
        v1.extend_from_slice(&identity);
        v1.extend_from_slice(&name(1));
        v1.extend_from_slice(&name(2));
        for path in &v1_paths {
            std::fs::write(path, &v1)?;
        }

        let (loaded, found) = load_from(&dir, identity, Mode::Verify);
        assert_eq!(found, "none");
        assert_eq!(loaded.path, dir.join(format!("warm-manifest-v2-{hex}.bin")));
        assert!(state(&loaded).entries.is_empty());
        assert!(flush_loaded(&loaded).is_none());
        *state(&loaded) = State { entries: Entries::from([(name(1), name(3))]), dirty: true };
        // Block the final rename after the temporary file was written.
        std::fs::create_dir(&loaded.path)?;
        assert!(flush_loaded(&loaded).unwrap().is_err());
        assert!(state(&loaded).dirty);
        assert_eq!(std::fs::read_dir(&dir)?.count(), 3);
        std::fs::remove_dir(&loaded.path)?;
        assert_eq!(flush_loaded(&loaded).unwrap()?, 1);
        let bytes = encode(&identity, vec![(name(1), name(3))]);
        for _ in 0..2 {
            let (again, found) = load_from(&dir, identity, Mode::On);
            assert_eq!(found, "current");
            assert_eq!(state(&again).entries.get(&name(1)), Some(&name(3)));
            assert!(flush_loaded(&again).is_none());
            assert_eq!(std::fs::read(&loaded.path)?, bytes);
        }
        for path in v1_paths {
            assert_eq!(std::fs::read(path)?, v1);
        }
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn damaged_manifest_rebuilds_from_new_descriptions_only() -> io::Result<()> {
        let dir = fixture("recovery")?;
        let id = parts().identity();
        let path = manifest_path(&dir, &id);
        std::fs::create_dir(&path)?;
        let (unreadable, _) = load_from(&dir, id, Mode::On);
        assert!(state(&unreadable).entries.is_empty());
        assert!(flush_loaded(&unreadable).is_none());
        std::fs::remove_dir(&path)?;
        let mut damaged = encode(&id, vec![(name(1), name(2)), (name(5), name(6))]);
        let mut truncated = damaged.clone();
        truncated.drain(HEADER + RECORD..HEADER + 2 * RECORD);
        damaged[HEADER + RECORD + 16] ^= 1;
        for bytes in [damaged, truncated, vec![0; HEADER - 1], encode(&[8; IDENTITY], vec![(name(1), name(3))])] {
            std::fs::write(&path, bytes)?;
            let (loaded, found) = load_from(&dir, id, Mode::On);
            assert_eq!(found, "invalid manifest");
            assert!(state(&loaded).entries.is_empty());
            let listed = state(&loaded).entries.contains_key(&name(1));
            assert_eq!(warm_decision(loaded.mode, true, listed, true), Warm::Normal);
            assert!(flush_loaded(&loaded).is_none());
            *state(&loaded) = State { entries: Entries::from([(name(1), name(4))]), dirty: true };
            assert_eq!(flush_loaded(&loaded).unwrap()?, 1);
            let (recovered, _) = load_from(&dir, id, Mode::On);
            assert_eq!(state(&recovered).entries, Entries::from([(name(1), name(4))]));
            assert!(flush_loaded(&recovered).is_none());
        }
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn publication_bounds_only_recognized_manifests() -> io::Result<()> {
        use std::time::{Duration, UNIX_EPOCH};
        let dir = fixture("retention")?;
        let old = |i: usize| manifest_path(&dir, &[i as u8; IDENTITY]);
        for i in 1..=KEEP_MANIFESTS + 1 {
            std::fs::write(old(i), encode(&[i as u8; IDENTITY], vec![]))?;
            let time = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + i as u64 * 60);
            File::options().write(true).open(old(i))?.set_modified(time)?;
        }
        let hex = blake3::Hash::from_bytes([92; IDENTITY]).to_hex();
        let untouched = [
            dir.join("warm-manifest-v1.bin"),
            dir.join(format!("warm-manifest-v1-{hex}.bin")),
            old(90),
            old(91).with_extension("123.tmp"),
        ];
        for path in &untouched {
            std::fs::write(path, encode(&[92; IDENTITY], vec![]))?;
            File::options().write(true).open(path)?.set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000))?;
        }
        std::fs::create_dir(old(93))?;
        // The oldest file is still in use, without any new entries to save.
        let (warm, found) = load_from(&dir, [1; IDENTITY], Mode::On);
        assert_eq!(found, "current");
        assert!(flush_loaded(&warm).is_none());
        let (loaded, _) = load_from(&dir, [99; IDENTITY], Mode::On);
        state(&loaded).dirty = true;
        assert_eq!(flush_loaded(&loaded).unwrap()?, 0);
        assert!(loaded.path.is_file());
        for i in 1..=KEEP_MANIFESTS + 1 {
            assert_eq!(old(i).is_file(), i == 1 || i > 3, "file {i}");
        }
        assert!(old(93).is_dir());
        assert!(untouched.iter().all(|path| path.is_file()));
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn manifest_only_checkpoint_retries_after_a_write_error() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("jackdaniels-checkpoint-{}-{nonce}", std::process::id()));
        let entries = Entries::from([(name(1), name(2))]);
        let (loaded, _) = load_from(&dir, [7; IDENTITY], Mode::On);
        *state(&loaded) = State { entries: entries.clone(), dirty: true };
        // A file in the directory's place forces a real failed write.
        std::fs::write(&dir, b"occupied")?;
        assert!(flush_loaded(&loaded).unwrap().is_err());
        assert!(state(&loaded).dirty);
        std::fs::remove_file(&dir)?;
        assert_eq!(flush_loaded(&loaded).unwrap()?, 1);
        assert_eq!(decode(&std::fs::read(&loaded.path)?, &loaded.identity), Some(entries));
        assert!(!state(&loaded).dirty);
        assert!(flush_loaded(&loaded).is_none());
        std::fs::remove_file(&loaded.path)?;
        std::fs::remove_dir(dir)
    }

    #[test]
    fn v2_round_trips_deterministically_and_replaces_the_whole_file() -> io::Result<()> {
        let identity = [7u8; IDENTITY];
        let entries = vec![(name(1), name(2)), (name(3), name(4)), (name(5), name(6))];
        let bytes = encode(&identity, entries.clone());
        assert_eq!(bytes.len(), HEADER + 3 * RECORD + blake3::OUT_LEN);
        let (body, digest) = bytes.split_at(HEADER + 3 * RECORD);
        assert_eq!(&body[..MAGIC.len()], b"VICMAN02");
        assert_eq!(digest, blake3::hash(body).as_bytes());
        let expected: Entries = entries.iter().copied().collect();
        assert_eq!(decode(&bytes, &identity), Some(expected));
        assert_eq!(bytes, encode(&identity, entries.iter().rev().copied().collect()));
        assert_eq!(decode(&bytes, &[8u8; IDENTITY]), None);
        let empty = encode(&identity, vec![]);
        assert_eq!(decode(&empty, &identity), Some(Entries::new()));

        let dir = fixture("replace")?;
        let path = manifest_path(&dir, &identity);
        write_whole(&path, &bytes)?;
        write_whole(&path, &empty)?;
        assert_eq!(std::fs::read(&path)?, empty);
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1, "no temporary file left");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn any_damaged_byte_truncation_or_suffix_rejects_the_whole_snapshot() {
        let id = parts().identity();
        let mut bytes = encode(&id, vec![(name(1), name(2)), (name(3), name(4))]);
        for i in 0..bytes.len() {
            assert!(decode(&bytes[..i], &id).is_none(), "truncated to {i} bytes");
            bytes[i] ^= 1;
            assert!(decode(&bytes, &id).is_none(), "flipped byte {i}");
            bytes[i] ^= 1;
        }
        for n in 1..=RECORD {
            bytes.push(9);
            assert!(decode(&bytes, &id).is_none(), "{n} extra bytes");
        }
    }

    #[test]
    fn even_a_matching_digest_requires_a_v2_header_and_whole_sorted_unique_records() {
        let id = parts().identity();
        let check_invalid = |mut body: Vec<u8>| {
            let digest = blake3::hash(&body);
            body.extend_from_slice(digest.as_bytes());
            assert!(decode(&body, &id).is_none());
        };
        let mut body = encode(&id, vec![(name(1), name(2)), (name(3), name(4))]);
        body.truncate(HEADER + 2 * RECORD);
        let mut v1 = body.clone();
        v1[..MAGIC.len()].copy_from_slice(b"VICMAN01");
        check_invalid(v1);
        let mut torn = body.clone();
        torn.pop();
        check_invalid(torn);
        body[HEADER..HEADER + 16].copy_from_slice(&name(3));
        check_invalid(body.clone());
        body[HEADER..HEADER + 16].copy_from_slice(&name(5));
        check_invalid(body);
    }

    #[test]
    fn only_32_hex_digit_keys_and_names_are_kept() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        assert_eq!(hex16(key).map(|b| to_hex(&b)).as_deref(), Some(key));
        let mut entries = Entries::new();
        assert!(note_into(&mut entries, key, name));
        assert!(!note_into(&mut entries, key, name), "the same entry is no change");
        for bad in [
            "",
            "abc",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
        ] {
            assert_eq!(hex16(bad), None, "{bad:?}");
            assert!(!note_into(&mut entries, bad, name));
            assert!(!note_into(&mut entries, key, bad));
        }
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn a_name_of_this_runs_own_is_never_kept_and_drops_the_entry() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        let later = "00112233445566778899aabbccddeeff";
        let mut entries = Entries::new();
        assert!(!described_into(&mut entries, key, Some(name), true));
        assert!(described_into(&mut entries, key, Some(name), false));
        assert!(!described_into(&mut entries, key, None, false));
        assert!(described_into(&mut entries, key, Some(later), true));
        assert!(entries.is_empty());
    }

    #[test]
    fn the_decision_passes_over_only_a_listed_blob_only_pipeline_on_disk() {
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            for warming in [false, true] {
                for listed in [false, true] {
                    for on_disk in [false, true] {
                        let expected = match (mode, warming && listed && on_disk) {
                            (Mode::On, true) => Warm::Skip,
                            (Mode::Verify, true) => Warm::Verify,
                            _ => Warm::Normal,
                        };
                        assert_eq!(warm_decision(mode, warming, listed, on_disk), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_off_verify_and_on() {
        let mode = |value: Option<&str>| parse_mode(value.map(OsStr::new));
        for off in ["0", "off", "OFF", " false ", "no", "No", "0\r"] {
            assert_eq!(mode(Some(off)), Mode::Off, "{off:?}");
        }
        assert_eq!(mode(Some("verify")), Mode::Verify);
        assert_eq!(mode(Some(" Verify")), Mode::Verify);
        for on in [None, Some("1"), Some(""), Some(" "), Some("on"), Some("TRUE"), Some("yes")] {
            assert_eq!(mode(on), Mode::On, "{on:?}");
        }
        for bogus in ["2", "disabled", "verify-all", "\"0\""] {
            assert_eq!(mode(Some(bogus)), Mode::On, "{bogus:?}");
        }
    }
}
