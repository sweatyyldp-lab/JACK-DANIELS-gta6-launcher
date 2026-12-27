#!/usr/bin/env bash
set -euo pipefail
# shellcheck source=linux/common.sh
source "$(dirname -- "${BASH_SOURCE[0]}")/common.sh"

mode=play
prepare_mode=
print_env=0
game=
game_dir=
while (($#)); do
    case $1 in
        --dry-run|--config|--prepare|--prepare-shaders|--translate)
            [[ $mode == play ]] || die 'Choose only one of --dry-run, --config or --prepare.'
            mode=${1#--}
            if [[ $mode == prepare ]]; then
                shift
                case ${1:-} in
                    full|balanced|fast) prepare_mode=$1 ;;
                    *) die '--prepare requires full, balanced or fast.' ;;
                esac
            fi ;;
        --print-env) print_env=1 ;;
        -h|--help)
            echo 'Usage: bash linux/run.sh [--print-env] [--dry-run] GAME_EXE_OR_DIR [-- jackdaniels run options...]'
            echo '       bash linux/run.sh [--print-env] --prepare full|balanced|fast GAME_EXE_OR_DIR'
            echo '       bash linux/run.sh [--print-env] --config'
            echo '       bash linux/run.sh [--print-env] --prepare-shaders|--translate GAME_DIR [-- options...]'
            echo 'Preparation scans the game directory without starting gameplay.'
            echo 'Only --print-env skips Wine/Proton. --dry-run loads the title and stops after import binding.'
            exit 0 ;;
        --)
            [[ $mode != prepare ]] || die '--prepare takes no additional arguments.'
            shift; break ;;
        -*) die "Unknown option $1. Put jackdaniels run options after --." ;;
        *) [[ -z $game ]] || die 'Pass one game path.'; game=$1 ;;
    esac
    shift
done

if [[ $mode == config ]]; then
    [[ -z $game && $# == 0 ]] || die '--config takes no game path or additional arguments.'
    args=(config)
else
    game=${game:-${JACKDANIELS_GAME_EXE:-}}
    [[ -n $game ]] || die 'Pass the game executable or folder, or set JACKDANIELS_GAME_EXE.'
    [[ $game != *$'\r'* && $game != *$'\n'* ]] || die 'Invalid game path.'
    if [[ $mode == prepare-shaders || $mode == translate ]]; then
        [[ $game == /* ]] || die 'Use an absolute Linux path for the game.'
    fi
    if [[ -d $game ]]; then
        [[ -f $game/game_scarlett_master.exe ]] || game=$game/game
        game=$game/game_scarlett_master.exe
    fi
    [[ -f $game && -r $game ]] || die "Game executable missing or unreadable: $game"
    [[ ${game,,} == *.exe ]] || die 'Choose the game executable (.exe) or its folder.'
    game=$(linux_path "$game")
    game_dir=$(dirname -- "$game")
    export JACKDANIELS_GAME_DIR
    JACKDANIELS_GAME_DIR=$(wine_path "$game_dir")
    if [[ $mode == prepare-shaders || $mode == translate ]]; then
        args=("$mode" "$JACKDANIELS_GAME_DIR" "$@")
    elif [[ $mode == prepare ]]; then
        # Scan the same directory the Windows launcher uses, including archives
        # alongside the executable, even when passed a parent or the file itself.
        args=(prepare-shaders "$(wine_path "$game_dir")" --prepare-mode "$prepare_mode")
    else
        # Only the wrapper controls execution. The second separator belongs to
        # clap and everything beyond it is a literal argument for the title.
        for arg in "$@"; do
            [[ $arg != -- ]] || break
            [[ $arg != --execute && $arg != --execute=* ]] || die 'Do not forward --execute. Omit --dry-run to play.'
        done
        args=(run "$(wine_path "$game")")
        if [[ $mode == play ]]; then args+=(--execute); fi
        args+=("$@")
    fi
fi

preflight
export JACKDANIELS_DATA_DIR JACKDANIELS_CACHE_DIR JACKDANIELS_SHADER_REPLACE
JACKDANIELS_DATA_DIR=$(wine_path "$data")
JACKDANIELS_CACHE_DIR=$(wine_path "$cache")
JACKDANIELS_SHADER_REPLACE=$(wine_path "$shaders")
# Some Proton builds lose the Windows process's stderr. An explicitly
# empty override disables the extra log, including under Proton.
if [[ $runner == proton ]]; then
    export JACKDANIELS_LOG_FILE=${JACKDANIELS_LOG_FILE-"$cache/last-run.log"}
fi
# Check before linux_path resolves links. A redirected log must not
# truncate an unrelated file or block launch on a pipe.
if [[ ${JACKDANIELS_LOG_FILE:-} == /* && ( -L $JACKDANIELS_LOG_FILE || ( -e $JACKDANIELS_LOG_FILE && ! -f $JACKDANIELS_LOG_FILE ) ) ]]; then
    printf 'Skipping non-regular JACKDANIELS log: %s\n' "$JACKDANIELS_LOG_FILE" >&2
    export JACKDANIELS_LOG_FILE=
fi
if ((!print_env)) && [[ -n ${JACKDANIELS_LOG_FILE:-} ]]; then
    printf 'JACKDANIELS log: %s\n' "$JACKDANIELS_LOG_FILE" >&2
fi
# Match the desktop launcher's FSR search order for direct and legacy launches.
# An explicit override (including an empty value) always wins.
if [[ ! -v JACKDANIELS_FSR_PATH ]]; then
    fsr_loader=amd_fidelityfx_loader_dx12.dll
    if [[ -f $bin/fsr/$fsr_loader ]]; then
        export JACKDANIELS_FSR_PATH="$bin/fsr"
    elif [[ -n $game_dir && -f $game_dir/bin/fsr/$fsr_loader ]]; then
        export JACKDANIELS_FSR_PATH="$game_dir/bin/fsr"
    fi
fi
# Explicit optional runtime folders, bindings and logs use Windows paths
# inside the CLI. Keep already translated Windows overrides intact.
extra_paths=()
for key in JACKDANIELS_FSR_PATH JACKDANIELS_DLSS_PATH JACKDANIELS_DLSS_INT8_DIR JACKDANIELS_STREAMLINE_DIR JACKDANIELS_XESS_PATH JACKDANIELS_SDL_PATH JACKDANIELS_MODS_DIR JACKDANIELS_MNK_BINDINGS JACKDANIELS_MFG_UNLOCKER JACKDANIELS_LOG_FILE; do
    value=${!key:-}
    [[ -n $value ]] || continue
    [[ $value != *$'\n'* && $value != *$'\r'* ]] || die "Invalid path for $key"
    case $value in
        [a-zA-Z]:[\\/]*|\\\\*) continue ;;
        /*) ;;
        *) die "Use an absolute Linux or Windows path for $key." ;;
    esac
    path=$(linux_path "$value")
    if [[ $key == JACKDANIELS_MNK_BINDINGS || $key == JACKDANIELS_MFG_UNLOCKER || $key == JACKDANIELS_LOG_FILE ]]; then
        extra_paths+=("$(dirname -- "$path")")
    else
        extra_paths+=("$path")
    fi
    mapped=$(wine_path "$path")
    export "$key=$mapped"
done
export VKD3D_CONFIG=${VKD3D_CONFIG-pipeline_library_app_cache}
if [[ $runner == proton ]]; then
    # MFG-Unlocker under Proton needs nvcuda exposed so Streamline's DLSS-G
    # wrapper can be patched (#3059). Respect an explicit override (including 0).
    if [[ -n ${JACKDANIELS_MFG_UNLOCKER:-} && ${JACKDANIELS_MFG_UNLOCKER} != 0 && ! -v PROTON_NVIDIA_NVCUDA ]]; then
        export PROTON_NVIDIA_NVCUDA=1
    fi
    export STEAM_COMPAT_INSTALL_PATH=${STEAM_COMPAT_INSTALL_PATH:-$bin}
    expose_paths "$bin" "$shaders" "$data" "$cache" "$WINEPREFIX" "${extra_paths[@]}"
    if [[ -n $game_dir ]]; then expose_paths "$game_dir"; fi
else
    export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:+$WINEDLLOVERRIDES;}d3d12,d3d12core,dxgi=n"
fi
export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:+$WINEDLLOVERRIDES;}d3dcompiler_47=n"
# Pass a Windows path to avoid GE-Proton routing the CLI via a GUI shim
# which loses stdout and the process exit status.
cmd=("$command_path" "$(wine_path "$bin/jackdaniels.exe")" "${args[@]}")
if ((print_env)); then
    printf 'Runner=%s\nWINEPREFIX=%s\nJACKDANIELS_DATA_DIR=%s\nJACKDANIELS_CACHE_DIR=%s\nJACKDANIELS_SHADER_REPLACE=%s\n' \
        "$runner" "$WINEPREFIX" "$JACKDANIELS_DATA_DIR" "$JACKDANIELS_CACHE_DIR" "$JACKDANIELS_SHADER_REPLACE"
    if [[ $runner == proton ]]; then printf 'PROTONPATH=%s\n' "$PROTONPATH"; fi
    if [[ -n ${PROTON_NVIDIA_NVCUDA:-} ]]; then printf 'PROTON_NVIDIA_NVCUDA=%s\n' "$PROTON_NVIDIA_NVCUDA"; fi
    if [[ -n ${JACKDANIELS_LOG_FILE:-} ]]; then printf 'JACKDANIELS_LOG_FILE=%s\n' "$JACKDANIELS_LOG_FILE"; fi
    if [[ -n ${JACKDANIELS_FSR_PATH:-} ]]; then printf 'JACKDANIELS_FSR_PATH=%s\n' "$JACKDANIELS_FSR_PATH"; fi
    printf '%q ' "${cmd[@]}"
    printf '\n'
    exit 0
fi
mkdir -p -- "$data" "$cache" "$WINEPREFIX"
cd -- "$data"
exec "${cmd[@]}"
