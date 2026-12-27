use super::*;

pub(super) const RAW_MOUSE_THREAD: &str = "JACKDANIELS_MOUSE_RAW_THREAD";

/// The ray tracing mode every launch passes as `JACKDANIELS_RT`, whatever the stored
/// `launch.rt` says (the config loader normalizes it to this too). PC Setup
/// reads it to describe the mode the game actually runs with.
pub(crate) const LAUNCH_RT: &str = "hardware";

// A manual uninstall can leave the backup and INI beside the restored
// loader. Only read contents when the two nonempty files are the same size.
pub(super) fn different_loaders(game_dir: &Path) -> std::io::Result<bool> {
    let original = game_dir.join("amd_fidelityfx_loader_xbox_original.dll");
    let active = game_dir.join("amd_fidelityfx_loader_xbox.dll");
    let (a, b) = (original.metadata()?, active.metadata()?);
    if !a.is_file() || !b.is_file() || a.len() == 0 || b.len() == 0 {
        return Ok(false);
    }
    if a.len() != b.len() {
        return Ok(true);
    }
    let (mut original, mut active) = (File::open(original)?, File::open(active)?);
    let (mut left, mut right) = ([0; 8192], [0; 8192]);
    let mut remaining = a.len();
    while remaining > 0 {
        let n = remaining.min(left.len() as u64) as usize;
        original.read_exact(&mut left[..n])?;
        active.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(true);
        }
        remaining -= n as u64;
    }
    Ok(false)
}

/// TrueKeys needs WM_INPUT on the game window (#250). Its INI can survive an
/// uninstall, and the original loader may have been renamed before the replacement
/// was installed. Require all three files before changing the Play child.
pub(super) fn apply_truekeys_compat(
    child: &mut Command,
    kind: Kind,
    game_dir: &Path,
    user_value: Option<&std::ffi::OsStr>,
) -> bool {
    if kind != Kind::Play || user_value.is_some() || game_dir.as_os_str().is_empty() {
        return false;
    }
    if !game_dir.join("truekeys.ini").is_file() || !different_loaders(game_dir).unwrap_or(false) {
        return false;
    }
    child.env(RAW_MOUSE_THREAD, "0");
    true
}

pub(super) const SUNSET_OVERLAY_THEME: &str = concat!(
    "vice;bg=#21162e;bg-elevated=#2d203d;surface=#38284a;surface-hover=#493358;",
    "border=#50385e;border-strong=#75517d;fg=#fff0e5;fg-muted=#dfc5df;",
    "fg-subtle=#bda2c6;accent=#f3a5bb;accent-fg=#25162e;ok=#79d9af;warn=#ffc28d;danger=#ff829d"
);

pub(super) fn overlay_theme_env(_theme: &config::Theme) -> String {
    SUNSET_OVERLAY_THEME.into()
}

/// The `JACKDANIELS_*` variables `prepare_command` sets (or leaves unset on purpose) from the
/// launcher's settings. The settings page's own launch keys (`SETTINGS` entries with an `env`,
/// such as `JACKDANIELS_RESOLUTION`) are managed too, through [`is_managed_jackdaniels_env`].
#[cfg(windows)]
pub(super) const MANAGED_JACKDANIELS_ENV_KEYS: &[&str] = &[
    "JACKDANIELS_LOG",
    "JACKDANIELS_GAME_DIR",
    "JACKDANIELS_CACHE_DIR",
    "JACKDANIELS_SHADER_REPLACE",
    "JACKDANIELS_DATA_DIR",
    "JACKDANIELS_DLSS_PATH",
    "JACKDANIELS_FSR_PATH",
    "JACKDANIELS_XESS_PATH",
    "JACKDANIELS_STREAMLINE_DIR",
    "JACKDANIELS_MNK_BINDINGS",
    "JACKDANIELS_OVERLAY_THEME",
    "JACKDANIELS_XESS_FG",
    "JACKDANIELS_MFG_UNLOCKER",
    "JACKDANIELS_DLSS_PRESET",
    "JACKDANIELS_RR_PRESET",
    "JACKDANIELS_DLSS_INT8",
    "JACKDANIELS_DLSS_INT8_DIR",
    "JACKDANIELS_DLSS_INT8_FG",
    "JACKDANIELS_OWNED",
    "JACKDANIELS_RT",
    "JACKDANIELS_SUBRENDER_WORKERS",
    "JACKDANIELS_LAZY_PIPELINES",
    "JACKDANIELS_HIDE_PIPELINE_BANNER",
    "JACKDANIELS_GAME_LANGUAGE",
    "JACKDANIELS_ULTRAWIDE",
    "JACKDANIELS_MODS_DIR",
    "JACKDANIELS_NO_LETTERBOX",
    "JACKDANIELS_NO_TEARING",
    "JACKDANIELS_VSYNC",
    "JACKDANIELS_ASYNC_COMPUTE",
    "JACKDANIELS_WEATHER_FIX",
    "JACKDANIELS_RAIN_FIX",
    "JACKDANIELS_DS_TRIGGERS",
    "JACKDANIELS_DS_HAPTICS",
    "JACKDANIELS_DS_TRIGGER_STRENGTH",
    "JACKDANIELS_DS_LIGHTBAR",
    "JACKDANIELS_MIP_BIAS",
    "JACKDANIELS_KEPT_MIPS_MB",
    "JACKDANIELS_DSTORAGE_CACHE_GB",
    "JACKDANIELS_DISPLAY",
];

/// A `JACKDANIELS_*` variable (its name in upper case) the launcher owns: cleared before each launch
/// so a value from an earlier run or the launcher's own environment cannot leak into this one.
/// Any other `JACKDANIELS_*` variable is a user's diagnostic or tuning override and passes through.
#[cfg(windows)]
pub(crate) fn is_managed_jackdaniels_env(upper_name: &str) -> bool {
    MANAGED_JACKDANIELS_ENV_KEYS.contains(&upper_name)
        || SETTINGS
            .iter()
            .filter_map(|def| def.env)
            .any(|key| key.eq_ignore_ascii_case(upper_name))
}

pub(super) const NATIVE_MODS_OVERRIDE: &str = "JACKDANIELS_NO_MODS";

#[cfg(all(windows, test))]
pub(super) fn prepare_command(config: &Config, root: &Path, kind: Kind) -> Result<Command> {
    prepare_command_for_adapter(config, root, kind, std::env::var_os("JACKDANIELS_WARP").as_deref())
}
#[cfg(all(windows, test))]
pub(super) fn prepare_command_for_adapter(
    config: &Config,
    root: &Path,
    kind: Kind,
    warp: Option<&std::ffi::OsStr>,
) -> Result<Command> {
    prepare_command_for_gpu(config, root, kind, warp, || Some("ampere".into()))
}

#[cfg(all(windows, test))]
pub(super) fn prepare_command_for_gpu(
    config: &Config,
    root: &Path,
    kind: Kind,
    warp: Option<&std::ffi::OsStr>,
    nvidia_arch: fn() -> Option<String>,
) -> Result<Command> {
    build_for_adapter(
        &LaunchContext,
        config,
        root,
        kind,
        true,
        LaunchAdapter {
            warp,
            display: None,
            nvidia_arch,
        },
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn dry_check(mut config: Config) -> Result<String> {
    config.validate()?;
    let ctx = LaunchContext::new(&mut config, Kind::Play)?;
    configure_for_vendor(&mut config, Kind::Play, crate::hardware::detect().vendor_id)?;
    let root = config.paths.jackdaniels_exe.parent().unwrap();
    let child = build(
        &ctx,
        &config,
        root,
        Kind::Play,
        ctx.inherited("JACKDANIELS_WARP"),
        false,
        None,
    )?;
    ctx.preflight(&child, true)
}

pub(super) fn build(
    ctx: &LaunchContext,
    config: &Config,
    root: &Path,
    kind: Kind,
    warp: Option<&std::ffi::OsStr>,
    write: bool,
    display: Option<(u32, u32)>,
) -> Result<Command> {
    build_for_adapter(
        ctx,
        config,
        root,
        kind,
        write,
        LaunchAdapter {
            warp,
            display,
            nvidia_arch: || {
                let hw = crate::hardware::detect();
                (hw.vendor_id == Some(0x10de)).then_some(hw.arch)
            },
        },
    )
}

struct LaunchAdapter<'a> {
    warp: Option<&'a std::ffi::OsStr>,
    display: Option<(u32, u32)>,
    nvidia_arch: fn() -> Option<String>,
}

// Windows normally inherits unmanaged variables without copying them
// onto Command. A wrapped launch uses a captured environment instead.
// Explicit child settings take precedence on either platform.
fn audio_defaults(child: &mut Command, inherited: impl Fn(&str) -> bool) {
    for (key, value) in [("JACKDANIELS_AUDIO_BUFFER_MS", "150"), ("JACKDANIELS_AUDIO_MMCSS", "1")] {
        let configured = child.get_envs().any(|(name, _)| name.eq_ignore_ascii_case(key));
        if !configured && !inherited(key) {
            child.env(key, value);
        }
    }
}

#[test]
fn audio_defaults_fill_only_unset_fields() {
    use std::ffi::OsStr;
    let mut child = Command::new("fixture");
    child.env("JACKDANIELS_AUDIO_BUFFER_MS", "200");
    audio_defaults(&mut child, |_| false);
    let fields: std::collections::BTreeMap<_, _> = child.get_envs().collect();
    assert_eq!(fields[OsStr::new("JACKDANIELS_AUDIO_BUFFER_MS")], Some(OsStr::new("200")));
    assert_eq!(fields[OsStr::new("JACKDANIELS_AUDIO_MMCSS")], Some(OsStr::new("1")));

    let mut child = Command::new("fixture");
    audio_defaults(&mut child, |key| key == "JACKDANIELS_AUDIO_MMCSS");
    assert_eq!(
        child.get_envs().collect::<Vec<_>>(),
        vec![(OsStr::new("JACKDANIELS_AUDIO_BUFFER_MS"), Some(OsStr::new("150")))]
    );
}

fn build_for_adapter(
    ctx: &LaunchContext,
    config: &Config,
    root: &Path,
    kind: Kind,
    write: bool,
    adapter: LaunchAdapter<'_>,
) -> Result<Command> {
    let LaunchAdapter {
        warp,
        display,
        nvidia_arch,
    } = adapter;
    let paths = &config.paths;
    config::validate_runner_target(&paths.jackdaniels_exe)?;
    if let Some(reason) = crate::cpu::incompatibility(&paths.jackdaniels_exe) {
        anyhow::bail!(reason);
    }
    let mut child = ctx.child(config, root, kind);
    child
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    child.env("JACKDANIELS_LOG", "info").env("NO_COLOR", "1");
    if kind == Kind::Profile {
        return Ok(child);
    }

    #[cfg(windows)]
    config::validate_path("gameDir", &paths.game_dir)?;
    config::validate_path("cacheDir", &paths.cache_dir)?;
    config::validate_path("shaderReplace", &paths.shader_replace)?;

    // Both run and prepare-shaders open this subdirectory. A valid cache
    // root can still contain a file or an inaccessible folder named shaders.
    let shaders = config::writable_dir(&paths.cache_dir.join("shaders"))?;
    if write {
        fs::create_dir_all(&shaders).with_context(|| {
            format!("Creating the shader cache directory: {}", shaders.display())
        })?;
    }
    child
        .env("JACKDANIELS_GAME_DIR", &paths.game_dir)
        .env("JACKDANIELS_CACHE_DIR", &paths.cache_dir);
    let shader_replace = crate::pcsetup::resolve_shader_replace_dir(config, root);
    let Some(dir) = shader_replace else {
        #[cfg(target_os = "linux")]
        anyhow::bail!(
            "Missing shader-replace folder. Extract the complete Linux archive or fix Settings → Advanced → Overrides → Shader replacements folder."
        );
        #[cfg(windows)]
        anyhow::bail!(
            "Missing 'shader-replace' folder next to MONPROJET.exe ({}). Extract the full MONPROJET-win64.zip archive (including the shader-replace folder) into one folder, not just the .exe files.",
            root.join("shader-replace").display()
        );
    };
    child.env("JACKDANIELS_SHADER_REPLACE", dir);
    let launch = &config.launch;
    if kind == Kind::Shaders {
        // Match the screen effects selected during play without requiring a writable profile.
        if paths.data_dir.is_absolute() {
            child.env("JACKDANIELS_DATA_DIR", &paths.data_dir);
        }
        // shader_cache::pipeline_host bypasses the offline hardware host for WARP.
        // Keep software validation independent of gameplay's plugin settings.
        if (!crate::platform::WRAPPED && launch.prepare_mode != "balanced")
            || warp.is_some_and(|v| v == "1")
        {
            return Ok(child);
        }
    } else {
        // A moved game folder can leave a stale, automatically saved path (#311).
        // Only a missing file should fall back. Keep reporting invalid or inaccessible paths.
        let saved_bindings = !paths.bindings.as_os_str().is_empty()
            && paths
                .bindings
                .try_exists()
                .context("Checking the key bindings file (Settings → Launcher → Folders → Key bindings file)")?;
        if saved_bindings {
            config::validate_path("bindings", &paths.bindings)
                .context("Key bindings file (Settings → Launcher → Folders → Key bindings file)")?;
        }
        let data = config::data_dir(&paths.data_dir)?;
        child.env("JACKDANIELS_DATA_DIR", data);
        let bindings_file = if saved_bindings {
            Some(paths.bindings.clone())
        } else if ctx.inherited("JACKDANIELS_MNK_BINDINGS").is_some() {
            None
        } else if !write {
            Some(crate::bindings::resolve_path(
                Path::new(""),
                &paths.game_dir,
                &paths.data_dir,
                root,
            ))
        } else {
            // A stale saved path falls back just like an unset one (#311).
            crate::bindings::write_resolved(
                Path::new(""),
                &paths.game_dir,
                &paths.data_dir,
                root,
                None,
                |file| {
                    if !file.is_file()
                        && let Err(err) = crate::bindings::create_defaults(file)
                    {
                        // A simultaneous editor save may have created it first.
                        if !file.is_file() {
                            return Err(err);
                        }
                    }
                    Ok(file.to_owned())
                },
            )
            .ok()
        };
        if let Some(bindings) = bindings_file {
            child.env("JACKDANIELS_MNK_BINDINGS", bindings);
        }
        child.env("JACKDANIELS_OVERLAY_THEME", overlay_theme_env(&config.theme));
    }

    // Balanced looks up Play's warm manifest before checking previously drawn shaders.
    // It hashes these environment values, including explicit defaults like JACKDANIELS_RT.
    // The offline host skips presentation plugins and the title's mod loader.
    let dlss_dir = resolve_runtime_dir(root, &paths.game_dir, "dlss", "nvngx_dlss.dll")
        .unwrap_or_else(|| root.join("dlss"));
    let fsr_dir = resolve_runtime_dir(
        root,
        &paths.game_dir,
        "fsr",
        "amd_fidelityfx_loader_dx12.dll",
    )
    .unwrap_or_else(|| root.join("fsr"));
    let xess_dir = resolve_runtime_dir(root, &paths.game_dir, "xess", "libxess.dll")
        .or_else(|| resolve_runtime_dir(root, &paths.game_dir, "xess", "libxess_fg.dll"))
        .unwrap_or_else(|| root.join("xess"));
    let streamline_dir =
        resolve_runtime_dir(root, &paths.game_dir, "streamline", "sl.interposer.dll");
    child
        .env(
            "JACKDANIELS_DLSS_PATH",
            ctx.inherited("JACKDANIELS_DLSS_PATH")
                .unwrap_or(dlss_dir.as_os_str()),
        )
        .env(
            "JACKDANIELS_FSR_PATH",
            ctx.inherited("JACKDANIELS_FSR_PATH")
                .unwrap_or(fsr_dir.as_os_str()),
        )
        .env(
            "JACKDANIELS_XESS_PATH",
            ctx.inherited("JACKDANIELS_XESS_PATH")
                .unwrap_or(xess_dir.as_os_str()),
        );
    let streamline_dir = ctx
        .inherited("JACKDANIELS_STREAMLINE_DIR")
        .or_else(|| streamline_dir.as_deref().map(Path::as_os_str));
    if let Some(dir) = streamline_dir {
        child.env("JACKDANIELS_STREAMLINE_DIR", dir);
    }
    let saved_settings = if paths.data_dir.is_absolute() {
        settings::load(&paths.data_dir).unwrap_or_default()
    } else {
        Values::new()
    };
    let choice = FrameGenChoice::resolve(|key| ctx.inherited(key), &saved_settings);
    if kind == Kind::Play
        && let Some(rate) = choice.xess
    {
        child.env("JACKDANIELS_XESS_FG", rate.to_string());
    }
    let runtime = dlss_fg_runtime(launch, streamline_dir.is_some(), choice, nvidia_arch);
    let mfg = match resolve_mfg_unlocker(root, &paths.game_dir, launch, runtime) {
        Ok(path) => path,
        // A stale optional DLL path must not block offline preparation.
        Err(error) if kind == Kind::Play => return Err(error),
        Err(_) => None,
    };
    if let Some(ref path) = mfg {
        child.env("JACKDANIELS_MFG_UNLOCKER", path);
        if write && kind == Kind::Play {
            mark_mfg_menu_seen(root);
        }
    } else if runtime == DlssFg::Int8 {
        child.env("JACKDANIELS_DLSS_INT8_FG", "1");
    }
    // Only Auto can delegate the display size and other options to uw-options.ini.
    let ultrawide = launch.ultrawide && launch.resolution == DEFAULT;
    let output = if launch.resolution != DEFAULT {
        Some(launch.resolution.as_str())
    } else if ultrawide {
        // Even outside auto_res's bounds, a fixed size in uw-options.ini can apply.
        None
    } else {
        let size = crate::hardware::default_resolution(&launch.console, display);
        (size != crate::hardware::default_resolution(&launch.console, None)).then_some(size)
    };
    if let Some(output) = output {
        let resolution = SETTINGS.iter().find(|def| def.key == "resolution").unwrap();
        child.env(resolution.env.unwrap(), output);
    }
    // The INT8 proxy and Unlocker both hook NGX. Never load them together,
    // including when the user selected INT8 upscaling with Ada 3x/4x.
    if launch.dlss_int8 != "off" && mfg.is_none() {
        let dir = resolve_runtime_dir(root, &paths.game_dir, "dlss-int8", "dlssg_sm86.dll")
            .unwrap_or_else(|| root.join("dlss-int8"));
        child
            .env("JACKDANIELS_DLSS_INT8", &launch.dlss_int8)
            .env("JACKDANIELS_DLSS_INT8_DIR", dir);
    }
    child
        .env("JACKDANIELS_RT", LAUNCH_RT)
        .env("JACKDANIELS_ULTRAWIDE", if ultrawide { "1" } else { "0" });
    // Optional mods never block shader preparation or Play. A missing
    // custom folder is reported in Mods and can be cleared there.
    if kind == Kind::Play || !crate::platform::WRAPPED {
        if launch.disable_native_mods {
            child.env(NATIVE_MODS_OVERRIDE, "1");
        } else if let Ok(Some(dir)) = crate::mods::extra_dir(config) {
            child.env("JACKDANIELS_MODS_DIR", dir);
        }
    }
    if let Some(bias) = launch.mip_bias {
        child.env("JACKDANIELS_MIP_BIAS", bias.to_string());
    }
    // GPU crash diagnostics: the engine's device-removed data (DRED) switch,
    // set only when on. Not managed: a `JACKDANIELS_D3D12_DRED` a user set by hand,
    // whatever its value, is a diagnostic override and reaches the game as is.
    let user_details = ctx
        .inherited(gpu_details::SWITCH)
        .map(ToOwned::to_owned)
        .or_else(|| std::env::var_os(gpu_details::SWITCH));
    gpu_details::apply_full(&mut child, launch, user_details.as_deref());
    // Auto inherits both overrides, including a disabled HID reader. Native
    // wins over SDL in the runtime, so reset that preference when requesting
    // SDL. Auto mode still allows HID fallback if SDL cannot open the pad.
    // `JACKDANIELS_SDL` (`0` keeps SDL3.dll unloaded, for triage of a pad crash) is
    // set by hand and never set or cleared here, as with `JACKDANIELS_SDL_PATH`:
    // managing it would clear it before every launch.
    match launch.ds_input {
        PlayStationInput::Auto => {}
        PlayStationInput::Native => {
            child
                .env("JACKDANIELS_DUALSENSE", "native")
                .env("JACKDANIELS_DS_SDL", "0");
        }
        PlayStationInput::Sdl => {
            child.env("JACKDANIELS_DUALSENSE", "auto").env("JACKDANIELS_DS_SDL", "1");
        }
    }
    if !crate::platform::WRAPPED && kind == Kind::Shaders {
        return Ok(child);
    }

    // Keep both hints for F10 toggles and frames where RR falls back to SR.
    // Auto leaves the runtime's driver-aware choice intact. "default" asks NGX.
    if launch.rr_preset != "auto" {
        child.env("JACKDANIELS_RR_PRESET", &launch.rr_preset);
    }
    if launch.dlss_preset != DEFAULT {
        child.env("JACKDANIELS_DLSS_PRESET", &launch.dlss_preset);
    }
    let owned = [
        (launch.ultimate_edition, "9PN4LLBR8RCH"),
        (launch.vice_city_pack, "9PLVSSH8849X"),
    ]
    .into_iter()
    .filter_map(|(owned, id)| owned.then_some(id))
    .collect::<Vec<_>>();
    if !owned.is_empty() {
        child.env("JACKDANIELS_OWNED", owned.join(","));
    }

    if launch.subrender_workers == 0 {
        child.env_remove("JACKDANIELS_SUBRENDER_WORKERS");
    } else {
        child.env("JACKDANIELS_SUBRENDER_WORKERS", launch.subrender_workers.to_string());
    }
    child.env("JACKDANIELS_LAZY_PIPELINES", if launch.lazy_pipelines { "1" } else { "0" });
    if launch.hide_pipeline_banner {
        child.env("JACKDANIELS_HIDE_PIPELINE_BANNER", "1");
    }
    if !launch.game_language.is_empty() && launch.game_language != "auto" {
        child.env("JACKDANIELS_GAME_LANGUAGE", &launch.game_language);
    }
    if launch.no_letterbox {
        child.env("JACKDANIELS_NO_LETTERBOX", "1");
    }
    if !launch.allow_tearing {
        child.env("JACKDANIELS_NO_TEARING", "1");
    }
    if launch.vsync {
        child.env("JACKDANIELS_VSYNC", "1");
    }
    if !launch.async_compute {
        child.env("JACKDANIELS_ASYNC_COMPUTE", "0");
    }
    if kind == Kind::Play && launch.steadier_sound {
        audio_defaults(&mut child, |key| {
            ctx.inherited(key).is_some() || (cfg!(windows) && std::env::var_os(key).is_some())
        });
    }
    if launch.weather_fix {
        child.env("JACKDANIELS_WEATHER_FIX", "1");
    }
    if kind == Kind::Play {
        child.env("JACKDANIELS_RAIN_FIX", if launch.rain_fix { "1" } else { "0" });
    } else {
        child.env_remove("JACKDANIELS_RAIN_FIX");
    }
    // DualSense: left unset when on, so they turn on only while a PlayStation
    // pad is connected (`1` would force the PS5 rumble curve on Xbox pads too).
    if !launch.ds_triggers {
        child.env("JACKDANIELS_DS_TRIGGERS", "0");
    }
    if !launch.ds_haptics {
        child.env("JACKDANIELS_DS_HAPTICS", "0");
    }
    if matches!(
        launch.ds_trigger_strength.as_str(),
        "strong" | "medium" | "weak" | "off"
    ) {
        child.env("JACKDANIELS_DS_TRIGGER_STRENGTH", &launch.ds_trigger_strength);
    }
    if launch.ds_lightbar != "dynamic" && !launch.ds_lightbar.is_empty() {
        child.env("JACKDANIELS_DS_LIGHTBAR", &launch.ds_lightbar);
    }
    if let Some(mb) = launch.kept_mips_mb {
        child.env("JACKDANIELS_KEPT_MIPS_MB", mb.to_string());
    }
    if let Some(cap) = launch.dstorage_cache_gb {
        child.env("JACKDANIELS_DSTORAGE_CACHE_GB", cap.to_string());
    }

    if kind == Kind::Shaders {
        return Ok(child);
    }
    // The Linux launcher cannot list the displays, so it has no such choice.
    if cfg!(windows)
        && let Some(display) = crate::displays::launch_value(&launch.game_display)
    {
        child.env("JACKDANIELS_DISPLAY", display);
    }
    ctx.play(&mut child, config);
    child.args(["--console", &launch.console]);
    for (flag, value) in [
        ("--stream-budget", launch.stream_budget),
        ("--card-budget", launch.card_budget),
    ] {
        if let Some(value) = value {
            child.arg(flag).arg(value.to_string());
        }
    }
    child.arg("--");
    if launch.skip_intro {
        child.arg("-skipToIIS");
    }
    Ok(child)
}

#[cfg(all(windows, test))]
mod sdl_switch_tests {
    use super::*;

    /// `JACKDANIELS_SDL=0` rules SDL out of a pad crash from the user's own
    /// environment: no input mode sets or removes it, and the launcher does
    /// not clear it as one of its own.
    #[test]
    fn jackdaniels_sdl_triage_switch_passes_through_every_input_mode() {
        const KEY: &str = "JACKDANIELS_SDL";
        assert!(!is_managed_jackdaniels_env(KEY), "{KEY} must reach the game when set by hand");
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                jackdaniels_exe: root.join("MONPROJET.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        for mode in [PlayStationInput::Auto, PlayStationInput::Native, PlayStationInput::Sdl] {
            config.launch.ds_input = mode;
            for kind in [Kind::Play, Kind::Shaders] {
                let child = prepare_command(&config, &root, kind).unwrap();
                assert!(
                    !child.get_envs().any(|(key, _)| key.eq_ignore_ascii_case(KEY)),
                    "{KEY} named by the launch in {mode:?} for {kind:?}"
                );
            }
        }
    }
}
