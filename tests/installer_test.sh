#!/usr/bin/env bash
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
SERVER_PID=""
FAILS=0

cleanup() {
    if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null; wait "$SERVER_PID" 2>/dev/null; fi
    rm -rf "$WORK"
}
trap cleanup EXIT

pass() { printf "ok   %s\n" "$1"; }
fail() { printf "FAIL %s\n" "$1"; FAILS=$((FAILS + 1)); }

OS="$(uname -s)"
ARCH="$(uname -m)"
case "$OS:$ARCH" in
    Linux:x86_64)          FILE="MovieBox_Linux_x64.tar.gz" ;;
    Linux:aarch64|Linux:arm64) FILE="MovieBox_Linux_arm64.tar.gz" ;;
    Linux:armv7l|Linux:armv6l) FILE="MovieBox_Linux_armv7.tar.gz" ;;
    Darwin:arm64|Darwin:aarch64) FILE="MovieBox_macOS_arm64.tar.gz" ;;
    Darwin:x86_64)         FILE="MovieBox_macOS_x64.tar.gz" ;;
    *) echo "SKIP: unsupported host $OS/$ARCH for installer tests"; exit 0 ;;
esac

RELEASE="$WORK/release"
DIST="$WORK/dist"
mkdir -p "$RELEASE" "$DIST"
cat > "$DIST/moviebox-tui" <<'EOF'
#!/bin/sh
echo "moviebox-tui 9.9.9"
EOF
chmod +x "$DIST/moviebox-tui"
tar -czf "$RELEASE/$FILE" -C "$DIST" ./moviebox-tui
cp "$RELEASE/$FILE" "$WORK/good-archive"

make_sums() {
    local hash
    if command -v sha256sum >/dev/null 2>&1; then
        hash="$(sha256sum "$RELEASE/$FILE" | awk '{print $1}')"
    else
        hash="$(shasum -a 256 "$RELEASE/$FILE" | awk '{print $1}')"
    fi
    printf '%s  %s\n# release v9.9.9\n' "$hash" "$FILE" > "$RELEASE/SHA256SUMS"
    printf 'AAAA\n' > "$RELEASE/SHA256SUMS.sig"
}
make_sums

mkdir -p "$WORK/shim-ok" "$WORK/shim-libressl"
cat > "$WORK/shim-ok/openssl" <<'EOF'
#!/bin/sh
case "${1:-}" in
    version) echo "OpenSSL 3.0.0" ;;
    enc)
        out=""
        prev=""
        for a in "$@"; do
            [ "$prev" = "-out" ] && out="$a"
            prev="$a"
        done
        [ -n "$out" ] && : > "$out"
        ;;
esac
exit 0
EOF
cat > "$WORK/shim-libressl/openssl" <<'EOF'
#!/bin/sh
[ "${1:-}" = "version" ] && echo "LibreSSL 4.0.0"
exit 0
EOF
chmod +x "$WORK/shim-ok/openssl" "$WORK/shim-libressl/openssl"

SAFE_PATH() { printf '%s:/usr/bin:/bin' "$1"; }

PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
python3 -m http.server "$PORT" --directory "$RELEASE" --bind 127.0.0.1 >/dev/null 2>&1 &
SERVER_PID=$!
READY=0
for _ in $(seq 1 50); do
    if curl -fs "http://127.0.0.1:$PORT/SHA256SUMS" >/dev/null 2>&1; then READY=1; break; fi
    sleep 0.1
done
[ "$READY" = 1 ] || { echo "FAIL server did not start"; exit 1; }
BASE_URL="http://127.0.0.1:$PORT"

FAKE_HOME="$WORK/home"
mkdir -p "$FAKE_HOME"
run_installer() { # extra installer args... ; shim dir is $1, rest shifted
    local shim="$1"; shift
    env -i \
        HOME="$FAKE_HOME" SHELL=/bin/bash \
        PATH="$(SAFE_PATH "$shim")" TERM=dumb NO_COLOR=1 \
        MOVIEBOX_RELEASE_URL="$BASE_URL" \
        MOVIEBOX_INSTALL_DIR="${MOVIEBOX_INSTALL_DIR:-}" \
        /bin/bash "$ROOT/install.sh" "$@"
}

BIN_DIR="$WORK/bin"
OUT="$(run_installer "$WORK/shim-ok" --version v9.9.9 --dir "$BIN_DIR" 2>&1)"
if [ $? -eq 0 ] && [ -x "$BIN_DIR/moviebox-tui" ] && "$BIN_DIR/moviebox-tui" --version 2>/dev/null | grep -q "9.9.9"; then
    pass "installs verified binary"
else
    fail "installs verified binary"; printf '%s\n' "$OUT"
fi

if grep -Fxq "export PATH=\"$BIN_DIR:\$PATH\"" "$FAKE_HOME/.bashrc" 2>/dev/null; then
    pass "adds PATH entry to .bashrc"
else
    fail "adds PATH entry to .bashrc"
fi

if grep -Fxq "export PATH=\"$BIN_DIR:\$PATH\"" "$FAKE_HOME/.bash_profile" 2>/dev/null; then
    pass "adds PATH entry to .bash_profile too"
else
    fail "adds PATH entry to .bash_profile too"
fi

OUT="$(run_installer "$WORK/shim-ok" --version v9.9.9 --dir "$WORK/bin-dry" --dry-run 2>&1)"
if [ $? -eq 0 ] && [ ! -e "$WORK/bin-dry/moviebox-tui" ]; then
    pass "--dry-run installs nothing"
else
    fail "--dry-run installs nothing"; printf '%s\n' "$OUT"
fi

OUT="$(run_installer "$WORK/shim-ok" --version v9.9.9 --dir "$BIN_DIR" --force 2>&1)"
if [ $? -eq 0 ] && printf '%s' "$OUT" | grep -q "Open a new terminal"; then
    pass "reinstall prints activation hint even when rc line exists"
else
    fail "reinstall prints activation hint even when rc line exists"; printf '%s\n' "$OUT"
fi

OUT="$(env -i HOME="$FAKE_HOME" SHELL=/bin/bash \
    PATH="$BIN_DIR:$(SAFE_PATH "$WORK/shim-ok")" TERM=dumb NO_COLOR=1 \
    MOVIEBOX_RELEASE_URL="$BASE_URL" \
    /bin/bash "$ROOT/install.sh" --version v9.9.9 --dir "$BIN_DIR" --yes 2>&1)"
if [ $? -eq 0 ] && [ -x "$BIN_DIR/moviebox-tui" ] && ! printf '%s' "$OUT" | grep -q "already installed. Use --force"; then
    pass "--yes reinstalls same version"
else
    fail "--yes reinstalls same version"; printf '%s\n' "$OUT"
fi

run_installer "$WORK/shim-ok" --version v9.9.9 --install-dir "$WORK/bin-flag" >/dev/null 2>&1
if [ -x "$WORK/bin-flag/moviebox-tui" ]; then
    pass "--install-dir flag works"
else
    fail "--install-dir flag works"
fi

MOVIEBOX_INSTALL_DIR="$WORK/bin-env" run_installer "$WORK/shim-ok" --version v9.9.9 >/dev/null 2>&1
if [ -x "$WORK/bin-env/moviebox-tui" ]; then
    pass "MOVIEBOX_INSTALL_DIR env works"
else
    fail "MOVIEBOX_INSTALL_DIR env works"
fi

printf 'tamper' >> "$RELEASE/$FILE"
run_installer "$WORK/shim-ok" --version v9.9.9 --dir "$WORK/bin-bad" >/dev/null 2>&1
if [ $? -ne 0 ] && [ ! -e "$WORK/bin-bad/moviebox-tui" ]; then
    pass "tampered archive rejected, nothing installed"
else
    fail "tampered archive rejected, nothing installed"
fi
cp "$WORK/good-archive" "$RELEASE/$FILE"

BREW_OPENSSL=""
for c in /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do
    [ -x "$c" ] && BREW_OPENSSL="$c"
done
if [ -z "$BREW_OPENSSL" ] && [ "$OS" = "Linux" ]; then
    run_installer "$WORK/shim-libressl" --version v9.9.9 --dir "$WORK/bin-noossl" >/dev/null 2>&1
    if [ $? -ne 0 ] && [ ! -e "$WORK/bin-noossl/moviebox-tui" ]; then
        pass "no usable openssl -> refuses to install"
    else
        fail "no usable openssl -> refuses to install"
    fi
else
    printf "skip no-usable-openssl check (system openssl candidate present)\n"
fi

run_installer "$WORK/shim-ok" --uninstall --dir "$BIN_DIR" >/dev/null 2>&1
if [ $? -eq 0 ] && [ ! -e "$BIN_DIR/moviebox-tui" ] && ! grep -Fxq "export PATH=\"$BIN_DIR:\$PATH\"" "$FAKE_HOME/.bashrc" 2>/dev/null; then
    pass "uninstall removes binary and PATH entry"
else
    fail "uninstall removes binary and PATH entry"
fi

if MOVIEBOX_RELEASE_URL="http://127.0.0.1.evil.example/sums" bash "$ROOT/install.sh" --dry-run --version v9.9.9 >/dev/null 2>&1; then
    fail "prefix-matching http mirror rejected"
else
    pass "prefix-matching http mirror rejected"
fi

if [ "$FAILS" -gt 0 ]; then
    echo "$FAILS installer test(s) failed"
    exit 1
fi
echo "all installer tests passed"
