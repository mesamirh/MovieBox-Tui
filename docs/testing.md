# Testing & QA

The test suite runs in an isolated process sandbox (`TEST_SANDBOX_DIR` in `src/config.rs`) that redirects `config_dir()`, `data_dir()`, and `cache_dir()` to temporary directories and blocks external browser launches (`open_external_url` in `src/net.rs`) so tests never touch host user files.

## 1. Test Layout

```text
MovieBox-TUI/
├── src/
│   └── **/*.rs                    # Inline unit tests (#[cfg(test)])
└── tests/
    ├── fixtures/
    │   ├── addons/manifest.json
    │   └── fourk/
    ├── addons_local_server.rs     # Offline AddonClient tests against a loopback server
    ├── addons_manifest.rs         # Addon manifest parsing and catalog checks
    ├── content_pipeline.rs        # Metadata pipeline, request_id isolation, cache keys
    ├── error_handling.rs          # Failure cleanup, error toasts, recovery
    ├── favorites_lifecycle.rs     # Favorites persistence, identity, navigation
    ├── fourk_fixtures.rs          # 4KHDHub HTML parser fixture checks
    ├── history_audit.rs           # Watch progress, series advancement, Lua reconciliation
    ├── installer_test.sh          # Shell/PowerShell installer verification
    ├── live_stream_verification.rs # Live CDN stream verification (opt-in, #[ignore])
    ├── player_contract.rs         # External player command construction (mpv/VLC/IINA)
    ├── properties.rs              # proptest checks (M3U, log redaction, text, themes)
    ├── settings_hub.rs            # Settings Hub tabs, choices, and option rows
    ├── tui_acceptance.rs          # Headless TUI rendering, themes, resize matrix
    └── update_lifecycle.rs        # Update checks, checksums, archive extract, binary swap
```

Inline unit tests under `src/` cover title normalization (`clean_moviebox_title`), HMAC-MD5 signing, byte-range partitioning, parsing helpers, and modal layout math. Integration tests under `tests/` exercise public behavior without mocking internal types.

## 2. Running Tests

```bash
# Full suite (unit + integration)
cargo test --all-features --locked

# Unit tests only
cargo test --lib --all-features --locked

# Single integration test file
cargo test --test tui_acceptance --all-features --locked

# Opt-in live network suite
cargo test --test live_stream_verification --all-features --locked -- --ignored
```

## 3. Code Hygiene & Static Analysis

```bash
cargo fmt -- --check
cargo check --all-targets --all-features --locked
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo audit
```

## 4. Manual QA Matrix

Because TUI rendering and player launches depend on the host environment, verify manually before releases across:

- **Terminals:** Ghostty, macOS Terminal.app, iTerm2, Windows Terminal, Linux VTE / Alacritty / Kitty, and `tmux`
- **Players:** `mpv`, `VLC`, `IINA`, and `termux-open` / Android Intents
- **Flows:** search/browse across providers, playback launch and terminal restore on exit, watch history updates, and single/season downloads
