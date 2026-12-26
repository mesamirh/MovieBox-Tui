#!/usr/bin/env bash
set -euo pipefail

APP_NAME="MovieBox-TUI"
BIN_NAME="moviebox-tui"
REPO="mesamirh/MovieBox-Tui"
DEFAULT_INSTALL_DIR="$HOME/.local/bin"
HEADER_PRINTED=0

VERSION=""
CUSTOM_DIR=""
FORCE=0
DRY_RUN=0
NO_MODIFY_PATH=0
UNINSTALL=0
PURGE=0
QUIET=0
YES=0
[ -n "${CI:-}" ] && QUIET=1

while [ $# -gt 0 ]; do
    case "$1" in
        --version=*|-v=*)
            VERSION="${1#*=}"
            shift
            ;;
        --version|-v)
            if [ $# -lt 2 ] || [ -z "${2:-}" ]; then
                printf "error: --version requires a release tag argument.\n" >&2
                exit 1
            fi
            VERSION="${2:-}"
            shift 2
            ;;
        --install-dir=*|--dir=*)
            CUSTOM_DIR="${1#*=}"
            shift
            ;;
        --install-dir|--dir)
            if [ $# -lt 2 ] || [ -z "${2:-}" ]; then
                printf "error: --install-dir requires a path argument.\n" >&2
                exit 1
            fi
            CUSTOM_DIR="${2:-}"
            shift 2
            ;;
        --force|-f)
            FORCE=1
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        --no-modify-path)
            NO_MODIFY_PATH=1
            shift
            ;;
        --uninstall)
            UNINSTALL=1
            shift
            ;;
        --purge)
            PURGE=1
            UNINSTALL=1
            shift
            ;;
        --quiet|-q)
            QUIET=1
            shift
            ;;
        --yes|-y)
            YES=1
            shift
            ;;
        --help|-h)
            cat << 'EOF'
MovieBox-TUI Installer

USAGE:
    curl -fsSL https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.sh | bash -s -- [OPTIONS]
    ./install.sh [OPTIONS]

OPTIONS:
    -v, --version <tag>    Install a specific release tag (default: latest)
        --install-dir <path>
                           Install binary to a custom directory (--dir alias;
                           or set MOVIEBOX_INSTALL_DIR)
    -f, --force            Reinstall even if already at the latest version
        --dry-run          Perform preflight checks without writing files
        --no-modify-path   Do not modify shell profile configuration
        --uninstall        Uninstall MovieBox-TUI from your system
        --purge            With --uninstall: also remove config/data/cache
    -q, --quiet            Only print errors and the final summary
    -y, --yes              Answer yes to prompts (reinstall if up to date)
    -h, --help             Show this help message

ADVANCED ENVIRONMENT:
    MOVIEBOX_RELEASE_URL   Download releases from this base URL instead of
                           GitHub (https, or http://127.0.0.1 / localhost
                           for mirrors and tests)
    MOVIEBOX_INSTALL_DIR   Same as --install-dir
EOF
            exit 0
            ;;
        *)
            printf "warning: ignoring unknown argument: %s\n" "$1" >&2
            shift
            ;;
    esac
done

if [ -n "$VERSION" ] && [ "$VERSION" != "local-test" ]; then
    case "$VERSION" in
        v*) ;;
        *) VERSION="v$VERSION" ;;
    esac
fi

if [ -z "$CUSTOM_DIR" ] && [ -n "${MOVIEBOX_INSTALL_DIR:-}" ]; then
    CUSTOM_DIR="$MOVIEBOX_INSTALL_DIR"
fi

while [ -n "$CUSTOM_DIR" ] && [ "${CUSTOM_DIR%/}" != "$CUSTOM_DIR" ]; do
    CUSTOM_DIR="${CUSTOM_DIR%/}"
done

IS_TTY=0
if [ -t 1 ]; then
    IS_TTY=1
fi

IS_COLOR=0
if [ -z "${NO_COLOR:-}" ] && [ "${TERM:-}" != "dumb" ] && [ -t 1 ]; then
    IS_COLOR=1
fi

if [ "$IS_COLOR" -eq 1 ]; then
    C_RESET="\033[0m"
    C_BOLD="\033[1m"
    C_BLUE="\033[34m"
    C_SAPPHIRE="\033[36m"
    C_LAVENDER="\033[35m"
    C_GREEN="\033[32m"
    C_YELLOW="\033[33m"
    C_RED="\033[31m"
    C_TEXT=""
    C_MUTED="\033[2m"
else
    C_RESET=""
    C_BOLD=""
    C_BLUE=""
    C_SAPPHIRE=""
    C_LAVENDER=""
    C_GREEN=""
    C_YELLOW=""
    C_RED=""
    C_TEXT=""
    C_MUTED=""
fi

cleanup() {
    if [ -n "${TMP_VER_FILE:-}" ] && [ -f "$TMP_VER_FILE" ]; then
        rm -f "$TMP_VER_FILE"
    fi
    if [ -n "${TMP_DIR:-}" ] && [ -d "$TMP_DIR" ]; then
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

log_step() {
    [ "$QUIET" -eq 1 ] && return 0
    printf "  %b%s%b %b%s%b\n" "$C_BLUE" "→" "$C_RESET" "$C_TEXT" "$1" "$C_RESET"
}

log_success() {
    [ "$QUIET" -eq 1 ] && return 0
    printf "  %b%s%b %b%s%b\n" "$C_GREEN" "✔" "$C_RESET" "$C_TEXT" "$1" "$C_RESET"
}

log_warn() {
    printf "  %b%s%b %b%s%b\n" "$C_YELLOW" "⚠" "$C_RESET" "$C_TEXT" "$1" "$C_RESET"
}

log_error() {
    printf "  %b%s%b %b%s%b\n" "$C_RED" "✖" "$C_RESET" "$C_TEXT" "$1" "$C_RESET" >&2
}

if [ "$(id -u 2>/dev/null || printf 1)" = "0" ] && [ -n "${SUDO_USER:-}" ]; then
    log_warn "Running under sudo: installing for root ($HOME). Your own shell will not find moviebox-tui afterwards — re-run without sudo for a per-user install."
fi

print_header() {
    if [ "$QUIET" -eq 1 ] || [ "$HEADER_PRINTED" -eq 1 ]; then
        return 0
    fi
    HEADER_PRINTED=1
    if [ "$IS_COLOR" -eq 1 ]; then
        printf "\n  %b%bMovieBox-TUI Installer%b\n" "$C_BOLD" "$C_LAVENDER" "$C_RESET"
        printf "  %b──────────────────────%b\n\n" "$C_MUTED" "$C_RESET"
    else
        printf "\n  MovieBox-TUI Installer\n"
        printf "  ----------------------\n\n"
    fi
}

run_spinner() {
    local message="$1"
    shift
    if [ "$QUIET" -eq 0 ] && [ "$IS_TTY" -eq 1 ] && [ "${TERM:-}" != "dumb" ]; then
        if [ "${1:-}" = "download_files" ]; then
            log_step "$message..."
            if "$@"; then
                printf "\033[1A\r\033[2K\033[1A\r\033[2K"
                return 0
            else
                return $?
            fi
        else
            printf "  %b→%b %s..." "$C_BLUE" "$C_RESET" "$message"
            if "$@"; then
                printf "\r\033[2K"
                return 0
            else
                local rc=$?
                printf "\n"
                return "$rc"
            fi
        fi
    fi
    log_step "$message..."
    "$@"
}

run_with_timeout() {
    local secs="$1"
    shift
    if command -v timeout >/dev/null 2>&1; then
        timeout "$secs" "$@"
        return $?
    fi
    if command -v gtimeout >/dev/null 2>&1; then
        gtimeout "$secs" "$@"
        return $?
    fi
    "$@" &
    local pid=$!
    local waited=0
    while kill -0 "$pid" 2>/dev/null; do
        if [ "$waited" -ge "$secs" ]; then
            kill "$pid" 2>/dev/null
            wait "$pid" 2>/dev/null
            return 124
        fi
        sleep 1
        waited=$((waited + 1))
    done
    wait "$pid"
}

do_uninstall() {
    print_header
    if [ "$DRY_RUN" -eq 1 ]; then
        log_step "[Dry Run] Would uninstall $APP_NAME (no files will be removed)."
        if command -v "$BIN_NAME" >/dev/null 2>&1; then
            log_step "[Dry Run] Would remove: $(command -v "$BIN_NAME")"
        fi
        log_step "[Dry Run] Would remove: $HOME/.local/bin/$BIN_NAME (if present)"
        exit 0
    fi
    log_step "Uninstalling $APP_NAME..."

    local found=0
    local target_paths=(
        "$HOME/.local/bin/$BIN_NAME"
        "/usr/local/bin/$BIN_NAME"
    )
    if [ -n "${PREFIX:-}" ]; then
        target_paths+=("$PREFIX/bin/$BIN_NAME")
    fi
    if [ -n "${CUSTOM_DIR:-}" ]; then
        target_paths+=("$CUSTOM_DIR/$BIN_NAME")
    fi

    if command -v "$BIN_NAME" >/dev/null 2>&1; then
        target_paths+=("$(command -v "$BIN_NAME")")
    fi

    local removed_dirs=()
    for path in "${target_paths[@]}"; do
        if [ -n "$path" ] && [ -f "$path" ]; then
            if [ -w "$path" ] || [ -w "$(dirname "$path")" ]; then
                rm -f "$path"
                log_success "Removed $path"
                found=1
            elif command -v sudo >/dev/null 2>&1; then
                if sudo -n rm -f "$path" 2>/dev/null; then
                    log_success "Removed $path (with sudo)"
                    found=1
                else
                    log_warn "Could not remove $path (needs sudo). Run: sudo rm -f $path"
                fi
            fi
            removed_dirs+=("$(dirname "$path")")
        fi
    done

    for dir in "${removed_dirs[@]+"${removed_dirs[@]}"}"; do
        rm -f "$dir/$BIN_NAME.old" "$dir/$BIN_NAME.old.exe" 2>/dev/null || true
        rm -f "$dir"/."$BIN_NAME".new.* "$dir"/.moviebox_update_staged* 2>/dev/null || true
        rm -f "$dir/moviebox_update_failed.txt" "$dir/moviebox_update_helper.bat" 2>/dev/null || true
    done

    local rc_files=("$HOME/.zshrc" "$HOME/.bashrc" "$HOME/.bash_profile" "$HOME/.config/fish/config.fish")
    for rc in "${rc_files[@]}"; do
        [ -f "$rc" ] || continue
        local changed=0
        for dir in "${removed_dirs[@]+"${removed_dirs[@]}"}"; do
            local tmp_rc
            tmp_rc=$(mktemp)
            grep -v -F -x \
                -e "export PATH=\"$dir:\$PATH\"" \
                -e "fish_add_path $dir" \
                -e "fish_add_path '$dir'" \
                "$rc" > "$tmp_rc" || true
            if ! cmp -s "$rc" "$tmp_rc"; then
                cat "$tmp_rc" > "$rc"
                changed=1
            fi
            rm -f "$tmp_rc"
        done
        if [ "$changed" -eq 1 ]; then
            log_success "Removed PATH entry from $rc"
        fi
    done

    if [ "$PURGE" -eq 1 ]; then
        local purge_dirs=(
            "${XDG_CONFIG_HOME:-$HOME/.config}/moviebox-tui"
            "${XDG_DATA_HOME:-$HOME/.local/share}/moviebox-tui"
            "${XDG_CACHE_HOME:-$HOME/.cache}/moviebox-tui"
            "$HOME/.config/moviebox-tui"
            "$HOME/Library/Application Support/moviebox-tui"
            "$HOME/Library/Caches/moviebox-tui"
        )
        for pdir in "${purge_dirs[@]}"; do
            case "$pdir" in
                "$HOME"/*)
                    if [ -d "$pdir" ]; then
                        rm -rf "$pdir"
                        log_success "Purged $pdir"
                        found=1
                    fi
                    ;;
            esac
        done
    fi

    if [ "$found" -eq 1 ]; then
        log_success "$APP_NAME was successfully uninstalled."
    else
        log_warn "No installed binary of $BIN_NAME was found."
    fi
    exit 0
}

if [ "$UNINSTALL" -eq 1 ]; then
    do_uninstall
fi

print_header

command -v curl >/dev/null 2>&1 || { log_error "curl is required but not installed. Please install curl."; exit 1; }
command -v tar >/dev/null 2>&1 || { log_error "tar is required but not installed. Please install tar."; exit 1; }

OS="$(uname -s)"
ARCH="$(uname -m)"
IS_TERMUX=0

if [ -n "${PREFIX:-}" ] && [[ "$PREFIX" == *com.termux* ]]; then
    IS_TERMUX=1
fi

if [ "$IS_TERMUX" -eq 1 ]; then
    if [ "$ARCH" = "aarch64" ] || [ "$ARCH" = "arm64" ]; then
        FILE="MovieBox_Android_arm64.tar.gz"
        PLATFORM_NAME="Android Termux (arm64)"
    else
        log_error "Unsupported Termux architecture ($ARCH). Only arm64/aarch64 is hosted. Use 'cargo install moviebox-tui'."
        exit 1
    fi
elif [ "$OS" = "Darwin" ]; then
    if [ "$ARCH" = "x86_64" ] && command -v sysctl >/dev/null 2>&1 \
        && [ "$(sysctl -in sysctl.proc_translated 2>/dev/null)" = "1" ]; then
        ARCH="arm64"
    fi
    if [ "$ARCH" = "arm64" ] || [ "$ARCH" = "aarch64" ]; then
        FILE="MovieBox_macOS_arm64.tar.gz"
        PLATFORM_NAME="macOS (arm64)"
    elif [ "$ARCH" = "x86_64" ]; then
        FILE="MovieBox_macOS_x64.tar.gz"
        PLATFORM_NAME="macOS (x86_64)"
    else
        FILE="MovieBox_macOS_Universal.tar.gz"
        PLATFORM_NAME="macOS (Universal)"
    fi
elif [ "$OS" = "Linux" ]; then
    if [ "$ARCH" = "x86_64" ]; then
        FILE="MovieBox_Linux_x64.tar.gz"
        PLATFORM_NAME="Linux (x86_64)"
    elif [ "$ARCH" = "aarch64" ] || [ "$ARCH" = "arm64" ]; then
        if command -v getconf >/dev/null 2>&1 && [ "$(getconf LONG_BIT 2>/dev/null)" = "32" ]; then
            log_error "Detected 32-bit userland on 64-bit ARM hardware ($ARCH kernel with 32-bit armhf OS)."
            log_error "Prebuilt Linux ARM64 binaries require 64-bit userland (aarch64)."
            printf "\n  %bℹ%b To run on 32-bit Raspberry Pi OS, compile natively via cargo:\n" "$C_SAPPHIRE" "$C_RESET" >&2
            printf "    %bsudo apt update && sudo apt install -y pkg-config libssl-dev%b\n" "$C_BOLD" "$C_RESET" >&2
            printf "    %bcargo install moviebox-tui --locked%b\n\n" "$C_BOLD" "$C_RESET" >&2
            exit 1
        fi
        FILE="MovieBox_Linux_arm64.tar.gz"
        PLATFORM_NAME="Linux (arm64)"
    elif [ "$ARCH" = "armv7l" ] || [ "$ARCH" = "armv6l" ] || [ "$ARCH" = "armhf" ]; then
        FILE="MovieBox_Linux_armv7.tar.gz"
        PLATFORM_NAME="Linux (armv7)"
    else
        log_error "Unsupported Linux architecture ($ARCH). Only x86_64, arm64 and armv7 are supported."
        exit 1
    fi
elif case "$OS" in MINGW*|MSYS*|CYGWIN*) true ;; *) false ;; esac; then
    log_error "Windows environment detected ($OS)."
    printf "\n  %bℹ%b Please use the official Windows PowerShell installer:\n" "$C_SAPPHIRE" "$C_RESET" >&2
    printf "    %birm https://github.com/%s/releases/latest/download/install.ps1 | iex%b\n\n" "$C_BOLD" "$REPO" "$C_RESET" >&2
    exit 1
else
    log_error "Unsupported Operating System ($OS)."
    exit 1
fi

TMP_VER_FILE=$(mktemp)

resolve_version() {
    if [ -n "$VERSION" ]; then
        printf "%s" "$VERSION" > "$TMP_VER_FILE"
        return 0
    fi
    if [ -n "${MOVIEBOX_RELEASE_URL:-}" ]; then
        printf "%s" "local-test" > "$TMP_VER_FILE"
        return 0
    fi

    local release_header
    release_header=$(curl -fsSI --connect-timeout 5 --max-time 15 "https://github.com/$REPO/releases/latest" 2>/dev/null || true)
    local tag=""
    if [ -n "$release_header" ]; then
        tag=$(printf "%s" "$release_header" | grep -i '^location:' | awk -F '/' '{print $NF}' | tr -d '\r\n')
    fi
    if [ -z "$tag" ]; then
        tag=$(curl -fsSL --connect-timeout 5 --max-time 15 "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null | grep '"tag_name":' | head -1 | awk -F '"' '{print $4}' || true)
    fi
    if [ -z "$tag" ]; then
        log_error "Could not resolve latest release version from GitHub."
        return 1
    fi
    printf "%s" "$tag" > "$TMP_VER_FILE"
}

run_spinner "[1/4] Checking environment & resolving version" resolve_version || exit 1
TARGET_VERSION=$(cat "$TMP_VER_FILE" 2>/dev/null || true)
rm -f "$TMP_VER_FILE"
TMP_VER_FILE=""

if [ -z "$TARGET_VERSION" ]; then
    log_error "Could not resolve release version."
    exit 1
fi

log_success "[1/4] $PLATFORM_NAME ($TARGET_VERSION)"

if [ -n "$CUSTOM_DIR" ]; then
    INSTALL_DIR="$CUSTOM_DIR"
elif [ "$IS_TERMUX" -eq 1 ]; then
    INSTALL_DIR="$PREFIX/bin"
else
    INSTALL_DIR="$DEFAULT_INSTALL_DIR"
fi

APP_PATH="$INSTALL_DIR/$BIN_NAME"

EXISTING_BIN=$(command -v "$BIN_NAME" 2>/dev/null || true)
if [ -n "$EXISTING_BIN" ] && [ -x "$EXISTING_BIN" ]; then
    CURRENT_VERSION=$("$EXISTING_BIN" --version 2>/dev/null | awk '{print $2}' || true)
    CURRENT_VERSION=${CURRENT_VERSION:-unknown}

    if [ "v$CURRENT_VERSION" = "$TARGET_VERSION" ] && [ "$FORCE" -eq 0 ]; then
        if [ "$YES" -eq 1 ]; then
            log_step "Reinstalling (--yes)..."
        elif [ "$QUIET" -eq 0 ] && [ "$IS_TTY" -eq 1 ] && [ "$DRY_RUN" -eq 0 ]; then
            printf "\n  %b%s%b %b%s%b\n" "$C_YELLOW" "ℹ" "$C_RESET" "$C_TEXT" "MovieBox-TUI $TARGET_VERSION is already installed at $EXISTING_BIN." "$C_RESET"
            printf "  Choose an action: [1] Reinstall  [2] Uninstall  [3] Exit: "
            if [ -e /dev/tty ]; then
                read -t 30 -r user_choice </dev/tty 2>/dev/null || user_choice="3"
            else
                read -t 30 -r user_choice || user_choice="3"
            fi
            case "$user_choice" in
                1)
                    log_step "Proceeding with reinstall..."
                    ;;
                2)
                    do_uninstall
                    ;;
                *)
                    log_success "No changes made. Exiting."
                    exit 0
                    ;;
            esac
        else
            log_success "MovieBox-TUI $TARGET_VERSION is already installed. Use --force to reinstall."
            exit 0
        fi
    fi
fi

if [ -n "${MOVIEBOX_RELEASE_URL:-}" ]; then
    case "${MOVIEBOX_RELEASE_URL}" in
        https://?*) ;;
        http://*)
            if ! printf '%s' "${MOVIEBOX_RELEASE_URL}" | grep -Eq '^http://(127\.0\.0\.1|localhost)(:[0-9]+)?(/|$)'; then
                log_error "MOVIEBOX_RELEASE_URL must use https:// (loopback http://127.0.0.1 or http://localhost allowed for local mirrors)."
                exit 1
            fi
            ;;
        *)
            log_error "MOVIEBOX_RELEASE_URL must use https:// (loopback http://127.0.0.1 or http://localhost allowed for local mirrors)."
            exit 1
            ;;
    esac
fi

if [ "$DRY_RUN" -eq 1 ]; then
    log_success "[Dry Run] Target package: $FILE"
    log_success "[Dry Run] Target install path: $APP_PATH"
    log_success "[Dry Run] All preflight checks passed."
    exit 0
fi

TMP_DIR=$(mktemp -d)

AVAIL_KB=$(df -k "$TMP_DIR" 2>/dev/null | awk 'NR==2 {print $4}')
case "$AVAIL_KB" in
    ''|*[!0-9]*) ;;
    *)
        if [ "$AVAIL_KB" -lt 65536 ]; then
            log_error "Not enough free disk space (need ~64 MB free in ${TMPDIR:-/tmp})."
            exit 1
        fi
        ;;
esac

if [ -n "${MOVIEBOX_RELEASE_URL:-}" ]; then
    URL="${MOVIEBOX_RELEASE_URL%/}/$FILE"
    CHECKSUM_URL="${MOVIEBOX_RELEASE_URL%/}/SHA256SUMS"
else
    URL="https://github.com/$REPO/releases/download/$TARGET_VERSION/$FILE"
    CHECKSUM_URL="https://github.com/$REPO/releases/download/$TARGET_VERSION/SHA256SUMS"
fi
SIG_URL="${CHECKSUM_URL%SHA256SUMS}SHA256SUMS.sig"

download_files() {
    curl -fsSL --retry 3 --connect-timeout 10 --speed-limit 1024 --speed-time 20 "$CHECKSUM_URL" -o "$TMP_DIR/SHA256SUMS" &
    local sums_pid=$!
    curl -fsSL --retry 3 --connect-timeout 10 --speed-limit 1024 --speed-time 20 "$SIG_URL" -o "$TMP_DIR/SHA256SUMS.sig" &
    local sig_pid=$!

    local ok=1
    if [ "$IS_TTY" -eq 1 ] && [ "$QUIET" -eq 0 ]; then
        curl -fSL --progress-bar --retry 3 --connect-timeout 10 --speed-limit 1024 --speed-time 20 "$URL" -o "$TMP_DIR/$FILE" || ok=0
    else
        curl -fsSL --retry 3 --connect-timeout 10 --speed-limit 1024 --speed-time 20 "$URL" -o "$TMP_DIR/$FILE" || ok=0
    fi
    wait "$sums_pid" || ok=0
    wait "$sig_pid" || ok=0
    if [ "$ok" -ne 1 ]; then
        if [ "$IS_TERMUX" -eq 1 ]; then
            printf "\n" >&2
            log_error "Failed to download $FILE."
            printf "  %bℹ%b Precompiled native Android binaries are hosted starting from v0.1.17+.\n" "$C_SAPPHIRE" "$C_RESET" >&2
            printf "  To install from source on Termux:\n" >&2
            printf "    %bpkg install -y rust clang && cargo install moviebox-tui --locked%b\n\n" "$C_BOLD" "$C_RESET" >&2
        fi
        return 1
    fi
}

resolve_openssl_rawin() {
    local candidate
    for candidate in \
        "$(command -v openssl 2>/dev/null || true)" \
        "/opt/homebrew/opt/openssl@3/bin/openssl" \
        "/usr/local/opt/openssl@3/bin/openssl"; do
        if [ -n "$candidate" ] && [ -x "$candidate" ]; then
            if "$candidate" version 2>/dev/null | grep -q '^OpenSSL '; then
                printf '%s' "$candidate"
                return 0
            fi
        fi
    done
    return 1
}

verify_signature() {
    local openssl_bin
    openssl_bin=$(resolve_openssl_rawin || true)
    if [ -z "$openssl_bin" ]; then
        local install_cmd=""
        if [ "$OS" = "Darwin" ] && command -v brew >/dev/null 2>&1; then
            install_cmd="HOMEBREW_NO_ENV_HINTS=1 brew install -q openssl@3"
        elif [ "$IS_TERMUX" -eq 1 ] && command -v pkg >/dev/null 2>&1; then
            install_cmd="pkg install -y openssl openssl-tool"
        elif command -v apt-get >/dev/null 2>&1; then
            install_cmd="sudo apt-get update -qq && sudo apt-get install -y -qq openssl"
        fi
        if [ -n "$install_cmd" ] && { [ "$YES" -eq 1 ] || { [ "$QUIET" -eq 0 ] && [ -e /dev/tty ]; }; }; then
            local do_install=0
            if [ "$YES" -eq 1 ]; then
                do_install=1
            else
                [ "$QUIET" -eq 0 ] && [ "$IS_TTY" -eq 1 ] && printf "\r\033[2K"
                printf "\n  %bℹ%b OpenSSL 3+ is required to verify the release signature.\n" "$C_SAPPHIRE" "$C_RESET" >&2
                printf "  Install via '%s'? [Y/n]: " "$install_cmd" >&2
                local ans=""
                read -t 30 -r ans </dev/tty 2>/dev/null || ans="n"
                case "$ans" in
                    ""|y|Y|yes|YES) do_install=1 ;;
                esac
            fi
            if [ "$do_install" -eq 1 ]; then
                log_step "Installing OpenSSL..."
                sh -c "$install_cmd" >/dev/null || true
                openssl_bin=$(resolve_openssl_rawin || true)
            fi
        fi
    fi
    if [ -z "$openssl_bin" ]; then
        [ "$QUIET" -eq 0 ] && [ "$IS_TTY" -eq 1 ] && printf "\r\033[2K"
        log_error "openssl (OpenSSL 3) is required to verify the release signature; refusing to install unverified."
        printf "  %bℹ%b Install openssl and re-run, e.g.:\n" "$C_SAPPHIRE" "$C_RESET" >&2
        if [ "$OS" = "Darwin" ]; then
            printf "    %bbrew install openssl@3%b\n" "$C_BOLD" "$C_RESET" >&2
        elif [ "$IS_TERMUX" -eq 1 ]; then
            printf "    %bpkg install -y openssl openssl-tool%b\n" "$C_BOLD" "$C_RESET" >&2
        else
            printf "    %bsudo apt install -y openssl%b (Debian/Ubuntu) or your distro equivalent\n" "$C_BOLD" "$C_RESET" >&2
        fi
        return 1
    fi
    cat > "$TMP_DIR/pub.pem" <<'EOF'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAlkMco1qVCU7q0MvdwoyourWFww2SSh2pFo6+IktBtfw=
-----END PUBLIC KEY-----
EOF
    "$openssl_bin" enc -base64 -d -A -in "$TMP_DIR/SHA256SUMS.sig" -out "$TMP_DIR/sig.raw" >/dev/null 2>&1 || return 1
    "$openssl_bin" pkeyutl -verify -rawin -pubin -inkey "$TMP_DIR/pub.pem" -in "$TMP_DIR/SHA256SUMS" -sigfile "$TMP_DIR/sig.raw" >/dev/null 2>&1
}

run_spinner "[2/4] Downloading $FILE" download_files || exit 1
log_success "[2/4] Downloaded $FILE"

verify_checksum() {
    local expected_sha
    expected_sha=$(awk -v file="$FILE" '{gsub(/^\*/, "", $2); if ($2 == file) print $1}' "$TMP_DIR/SHA256SUMS")
    if [ -z "$expected_sha" ]; then
        return 1
    fi

    local actual_sha=""
    if command -v sha256sum >/dev/null 2>&1; then
        actual_sha=$(sha256sum "$TMP_DIR/$FILE" | awk '{print $1}')
    elif command -v shasum >/dev/null 2>&1; then
        actual_sha=$(shasum -a 256 "$TMP_DIR/$FILE" | awk '{print $1}')
    elif command -v openssl >/dev/null 2>&1; then
        actual_sha=$(openssl dgst -sha256 "$TMP_DIR/$FILE" | awk '{print $NF}')
    else
        return 1
    fi

    [ "$actual_sha" = "$expected_sha" ]
}

verify_all() {
    if [ -z "${MOVIEBOX_RELEASE_URL:-}" ] \
        && ! grep -Fxq "# release $TARGET_VERSION" "$TMP_DIR/SHA256SUMS"; then
        log_error "Signed checksums are not bound to $TARGET_VERSION; refusing to install."
        return 1
    fi
    verify_checksum && verify_signature
}

run_spinner "[3/4] Verifying checksum and release signature" verify_all || exit 1
log_success "[3/4] Verified checksum and signature"

mkdir -p "$INSTALL_DIR" 2>/dev/null || true
if [ ! -w "$INSTALL_DIR" ] && [ ! -w "$(dirname "$INSTALL_DIR")" ]; then
    INSTALL_DIR="$HOME/.local/bin"
    APP_PATH="$INSTALL_DIR/$BIN_NAME"
    mkdir -p "$INSTALL_DIR" 2>/dev/null || true
fi

install_binary() {
    local staged="$INSTALL_DIR/.${BIN_NAME}.new.$$"
    if ! tar -xzOf "$TMP_DIR/$FILE" "./$BIN_NAME" > "$staged" 2>/dev/null \
        && ! tar -xzOf "$TMP_DIR/$FILE" "$BIN_NAME" > "$staged" 2>/dev/null; then
        rm -f "$staged"
        return 1
    fi
    if [ ! -s "$staged" ]; then
        rm -f "$staged"
        return 1
    fi
    chmod 755 "$staged" || { rm -f "$staged"; return 1; }
    if ! run_with_timeout 10 "$staged" --version >/dev/null 2>&1; then
        rm -f "$staged"
        return 1
    fi
    if [ -f "$APP_PATH" ]; then
        cp "$APP_PATH" "$APP_PATH.old" 2>/dev/null || true
    fi
    mv -f "$staged" "$APP_PATH"
}

run_spinner "[4/4] Installing binary to $INSTALL_DIR" install_binary || exit 1
log_success "[4/4] Installed binary"

if [ "$DRY_RUN" -eq 0 ]; then
    set +e
    smoke_output=$(run_with_timeout 10 "$APP_PATH" --version 2>&1)
    smoke_status=$?
    set -e
    if [ "$smoke_status" -ne 0 ]; then
        if [ -f "$APP_PATH.old" ]; then
            cp "$APP_PATH.old" "$APP_PATH" 2>/dev/null && log_warn "Restored previous binary from $APP_PATH.old"
        fi
        log_error "Installed binary failed execution smoke test ($APP_PATH, exit code $smoke_status):"
        if [ -n "$smoke_output" ]; then
            printf "  %s\n" "$smoke_output" >&2
        else
            printf "  (Process terminated with exit status %d without output)\n" "$smoke_status" >&2
        fi
        if [ "$IS_TERMUX" -eq 1 ]; then
            printf "\n  %bℹ%b If Termux rejects the binary, install via cargo:\n" "$C_SAPPHIRE" "$C_RESET" >&2
            printf "    %bpkg install -y rust clang && cargo install moviebox-tui --locked%b\n\n" "$C_BOLD" "$C_RESET" >&2
        elif [ "$OS" = "Darwin" ]; then
            printf "\n  %bℹ%b If macOS rejects the binary (older macOS or Gatekeeper), install via cargo:\n" "$C_SAPPHIRE" "$C_RESET" >&2
            printf "    %bcargo install moviebox-tui --locked%b\n\n" "$C_BOLD" "$C_RESET" >&2
        elif [ "$OS" = "Linux" ] && { [ "$ARCH" = "aarch64" ] || [ "$ARCH" = "arm64" ]; }; then
            printf "\n  %bℹ%b If your Linux distribution kernel or environment rejects the binary, install via cargo:\n" "$C_SAPPHIRE" "$C_RESET" >&2
            printf "    %bcargo install moviebox-tui --locked%b\n\n" "$C_BOLD" "$C_RESET" >&2
        fi
        exit 1
    fi
fi
SHELL_MODIFIED=""
ACTIVATION_RC=""
UNSUPPORTED_SHELL=""
PATH_IN_CURRENT=0
if echo "$PATH" | tr ':' '\n' | grep -Fqx "$INSTALL_DIR" 2>/dev/null; then
    PATH_IN_CURRENT=1
fi

detect_shell() {
    local detected=""
    if command -v ps >/dev/null 2>&1; then
        detected=$(ps -p "$PPID" -o comm= 2>/dev/null | awk '{print $1}' | sed 's/^-//' | sed 's/.*\///' || true)
    fi
    case "$detected" in
        zsh|bash|fish|nu|xonsh|tcsh) printf '%s' "$detected"; return 0 ;;
    esac
    basename "${SHELL:-bash}"
}

ensure_path_line() {
    local rc_file="$1" line="$2"
    mkdir -p "$(dirname "$rc_file")" 2>/dev/null || return 0
    if ! touch "$rc_file" 2>/dev/null; then
        log_warn "Could not write $rc_file (PATH not updated there)."
        return 0
    fi
    if grep -Fxq -- "$line" "$rc_file"; then
        return 0
    fi
    if printf "\n%s\n" "$line" >> "$rc_file"; then
        printf '%s' "$rc_file"
    fi
}

note_shell_modified() {
    if [ -n "$SHELL_MODIFIED" ]; then
        SHELL_MODIFIED="$SHELL_MODIFIED, $1"
    else
        SHELL_MODIFIED="$1"
    fi
}

if [ "$NO_MODIFY_PATH" -eq 0 ]; then
    CURRENT_SHELL="$(detect_shell)"

    ESCAPED_BASH=$(printf '%s' "$INSTALL_DIR" | sed 's/\\/\\\\/g; s/"/\\"/g; s/\$/\\$/g; s/`/\\`/g')
    ESCAPED_FISH=$(printf '%s' "$INSTALL_DIR" | sed "s/'/'\\\\''/g")
    BASH_LINE="export PATH=\"$ESCAPED_BASH:\$PATH\""
    FISH_LINE="fish_add_path '$ESCAPED_FISH'"

    changed_rc=""
    case "$CURRENT_SHELL" in
        zsh)
            changed_rc="$(ensure_path_line "$HOME/.zshrc" "$BASH_LINE")"
            ACTIVATION_RC="$HOME/.zshrc"
            ;;
        bash)
            changed_rc="$(ensure_path_line "$HOME/.bashrc" "$BASH_LINE")"
            ACTIVATION_RC="$HOME/.bashrc"
            if [ -n "$changed_rc" ]; then note_shell_modified "$changed_rc"; fi
            changed_rc="$(ensure_path_line "$HOME/.bash_profile" "$BASH_LINE")"
            ;;
        fish)
            changed_rc="$(ensure_path_line "$HOME/.config/fish/config.fish" "$FISH_LINE")"
            ACTIVATION_RC="$HOME/.config/fish/config.fish"
            ;;
        *)
            UNSUPPORTED_SHELL="$CURRENT_SHELL"
            ;;
    esac
    if [ -n "$changed_rc" ]; then note_shell_modified "$changed_rc"; fi
fi

PLAYER_DETECTED=""
if [ "$OS" = "Darwin" ]; then
    if command -v iina >/dev/null 2>&1 || command -v iina-cli >/dev/null 2>&1 || [ -d "/Applications/IINA.app" ] || [ -d "$HOME/Applications/IINA.app" ]; then
        PLAYER_DETECTED="IINA"
    elif command -v mpv >/dev/null 2>&1 || [ -d "/Applications/mpv.app" ] || [ -d "$HOME/Applications/mpv.app" ]; then
        PLAYER_DETECTED="mpv"
    elif command -v vlc >/dev/null 2>&1 || [ -d "/Applications/VLC.app" ] || [ -d "$HOME/Applications/VLC.app" ]; then
        PLAYER_DETECTED="VLC"
    fi
else
    if command -v mpv >/dev/null 2>&1 || [ -f "$HOME/.local/share/flatpak/exports/bin/io.mpv.Mpv" ] || [ -f "/var/lib/flatpak/exports/bin/io.mpv.Mpv" ]; then
        PLAYER_DETECTED="mpv"
    elif command -v vlc >/dev/null 2>&1 || [ -f "$HOME/.local/share/flatpak/exports/bin/org.videolan.VLC" ] || [ -f "/var/lib/flatpak/exports/bin/org.videolan.VLC" ]; then
        PLAYER_DETECTED="VLC"
    elif command -v termux-open >/dev/null 2>&1 || command -v termux-am >/dev/null 2>&1; then
        PLAYER_DETECTED="Android Player (termux intent)"
    fi
fi
printf "\n"
printf "  %bBinary%b   %b%s%b\n" "$C_MUTED" "$C_RESET" "$C_TEXT" "$APP_PATH" "$C_RESET"

if [ -n "$PLAYER_DETECTED" ]; then
    printf "  %bPlayer%b   %b%s (ready)%b\n" "$C_MUTED" "$C_RESET" "$C_GREEN" "$PLAYER_DETECTED" "$C_RESET"
elif [ "$IS_TERMUX" -eq 1 ]; then
    printf "  %bPlayer%b   %bNone detected (pkg install -y termux-tools)%b\n" "$C_MUTED" "$C_RESET" "$C_SAPPHIRE" "$C_RESET"
else
    printf "  %bPlayer%b   %bNone detected (mpv, VLC, or IINA recommended)%b\n" "$C_MUTED" "$C_RESET" "$C_SAPPHIRE" "$C_RESET"
fi

if [ -n "$SHELL_MODIFIED" ]; then
    printf "  %bShell%b    %bPATH added to %s%b\n" "$C_MUTED" "$C_RESET" "$C_LAVENDER" "$SHELL_MODIFIED" "$C_RESET"
fi

if [ "$PATH_IN_CURRENT" -eq 1 ]; then
    printf "  %bRun%b      %bmoviebox-tui%b\n" "$C_MUTED" "$C_RESET" "$C_GREEN" "$C_RESET"
fi
printf "\n"

if [ -z "$PLAYER_DETECTED" ]; then
    if [ "$IS_TERMUX" -eq 1 ]; then
        printf "  %bℹ%b Note: Run %b'pkg install -y termux-tools'%b to enable video playback on Termux.\n" "$C_SAPPHIRE" "$C_RESET" "$C_BOLD" "$C_RESET"
        printf "    Streams play via external Android players (VLC, MX Player, or Just Player).\n\n"
    else
        printf "  %bℹ%b Note: A media player (mpv, VLC, or IINA) is recommended for video playback.\n\n" "$C_SAPPHIRE" "$C_RESET"
    fi
elif [ "$IS_TERMUX" -eq 1 ]; then
    printf "  %bℹ%b Streams will open in your default Android video player (VLC, MX Player, or Just Player).\n\n" "$C_SAPPHIRE" "$C_RESET"
fi

if [ "$PATH_IN_CURRENT" -eq 0 ] && [ "$NO_MODIFY_PATH" -eq 0 ]; then
    if [ -n "$UNSUPPORTED_SHELL" ]; then
        printf "  %bℹ%b Shell '%s' detected: add %b%s%b to your PATH in its configuration,\n" "$C_SAPPHIRE" "$C_RESET" "$UNSUPPORTED_SHELL" "$C_BOLD" "$INSTALL_DIR" "$C_RESET"
        printf "    or run the binary by full path: %b%s%b\n\n" "$C_BOLD" "$APP_PATH" "$C_RESET"
    elif [ -n "$ACTIVATION_RC" ]; then
        printf "  %bℹ%b %b%s%b is not on this shell's PATH yet. Open a new terminal,\n" "$C_SAPPHIRE" "$C_RESET" "$C_BOLD" "$INSTALL_DIR" "$C_RESET"
        printf "    or run: %bsource %s%b\n\n" "$C_BOLD" "$ACTIVATION_RC" "$C_RESET"
    else
        printf "  %bℹ%b Open a new terminal to reload PATH (or run %b%s%b directly).\n\n" "$C_SAPPHIRE" "$C_RESET" "$C_BOLD" "$APP_PATH" "$C_RESET"
    fi
fi
