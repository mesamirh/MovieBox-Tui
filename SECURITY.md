# Security Policy

## Reporting a vulnerability

Report security issues privately using GitHub's "Report a vulnerability" button in the repository's **Security** tab. Do not open a public issue.

Include the affected version, your platform, reproduction steps, and what happened. Logs are helpful and safe to share because URLs are stripped to `scheme://host`, home paths are shortened to `~`, and headers, queries, and history are omitted (see `docs/debugging.md`).

## Supported versions

Only the latest release gets fixes. Fixes land on `main` first and go out in the next release.

## Release integrity

Release artifacts ship with an Ed25519-signed `SHA256SUMS` file, verified by clients before self-updating and by the manifest workflows. If a checksum or signature fails, do not run the binary and report it as a security issue.

## Scope

MovieBox-TUI is a client for third-party streaming sources and does not host any media. Its local HTTP proxy binds to loopback only and checks hosts against an allowlist (`src/proxy.rs`). Downloaded media and playlists are written only to the configured download and cache directories.
