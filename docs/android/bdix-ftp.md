# BDIX and FTP Servers (Android)

## BDIX providers

CircleFTP and DhakaFlix are media servers that answer only from Bangladeshi ISP networks
peering with BDIX. Being on Wi-Fi — or being in Bangladesh — does not imply access, so the app
checks instead of guessing.

* **Same check as the TUI.** The probe is upstream's `providers::bdix::probe_reachability`
  (the TUI runs it at start-up too), wrapped by the adapter's `probe_bdix`. Each provider gets a
  short HTTP request with a 3-second timeout; the app shows *reachable*, *unreachable*,
  *checking* or *unknown* (not checked yet, or the check itself failed) per provider.
* **When it runs.** At app start, after the default network changes (Wi-Fi ↔ mobile, VPN on/off;
  debounced by 3 seconds so flapping connections do not trigger bursts), and when the user taps
  **Settings → Network & BDIX → Re-check BDIX**. Never on a timer. The automatic checks can be
  turned off ("Check automatically when the network changes"); the button always works.
* **What it changes.** Unreachable BDIX providers are skipped in "all sources" searches and
  marked in the UI; the user can still pick them explicitly. Nothing is hidden permanently — the
  next network change re-checks.

> **Testing status:** the BDIX code paths are covered by unit tests and by the upstream probe,
> but they have **not** been verified from a BDIX-connected network during this port. Outside
> BDIX the probe correctly reports both providers as unreachable. Reports from users on BDIX
> ISPs are welcome.

## FTP and FTPS servers

Settings → Network & BDIX → **FTP servers** manages the user's own servers:

* **Add / edit:** name, host, port, user name (empty for anonymous), password, *Use TLS
  (FTPS)*, start folder, *Legacy file names (Latin-1)* for old servers whose names look garbled.
* **Test connection** logs in (with TLS when enabled) and reports whether the connection is
  encrypted and whether the server supports resuming (`REST STREAM`), machine-readable listings
  (`MLSD`) and UTF-8 names.
* **Browse** folders, play or download files, and pin a folder as the start folder.
* **Enable/disable** a server without deleting it (disabled servers are left out of search).
* **Remove** a server; its stored password is deleted with it, downloaded files stay.

### Credentials

* Passwords are encrypted with an AES-256-GCM key generated inside the **Android Keystore**
  (the key never leaves it); only the ciphertext is stored in the app database. Tests check the
  database file itself contains no plaintext password.
* A password is decrypted only to open a connection to *that* server, held in memory for that
  call, and never logged — the native core also caps log verbosity because the FTP library
  traces raw commands at trace level.
* If decryption fails (e.g. the Keystore was reset) the app sends nothing and asks for the
  password again.

### Encryption and certificates

* **FTPS** is explicit TLS (`AUTH TLS`) on the normal port; both the control and the data
  connections are encrypted. Implicit FTPS (port 990) is not supported.
* A server with a certificate from a trusted authority just works. Home servers usually have
  self-signed certificates: the connection is refused, and the app shows the certificate's
  SHA-256 fingerprint and asks whether to **trust this exact certificate**. When confirmed, the
  fingerprint is pinned: later connections accept only that certificate (signatures are still
  verified), and a changed certificate is refused until the user trusts it again.
* **Plain FTP** with a user name sends the password unencrypted. The app requires the user to
  acknowledge a warning before saving such a server and labels it in the list. Anonymous plain
  FTP shows no warning.

### Connections

* Passive mode only (EPSV, then PASV). The address inside a PASV reply is ignored and the
  control connection's address is used, which fixes servers behind NAT and prevents a server
  from redirecting the data connection to another host.
* Timeouts: 15 seconds for connecting and server replies by default; a download that receives no
  data for 60 seconds is retried on a new connection.

### Streaming

Media3 cannot read FTP, so the adapter starts a **loopback HTTP bridge** per playback:
`http://127.0.0.1:<port>/<128-bit random token>/<file name>`. The token stops other apps on the
device from using it. A `Range` request becomes `REST <offset>` + `RETR`, so ExoPlayer seeks
normally; at most two FTP sessions are used at once and idle ones are reused. If the server
lacks `REST STREAM`, playback still works from the start and the player explains that seeking
is unavailable (download the file instead).

### Downloads

FTP downloads join the regular download queue (same notifications, pause/resume, Wi-Fi-only
and concurrency settings). Data goes to `<name>.part`; resuming continues from its length with
`REST` when supported (otherwise it restarts cleanly), interrupted connections are retried with
back-off, and the result is checked against `SIZE` before the file is renamed into place. Files
land in `Movies/MovieBox/FTP/<server>/`; server-supplied names are sanitised (no path
separators, no `..`, reserved characters replaced, length capped with the extension kept).

### Search index

Searching an FTP server uses an index built by walking it from the start folder (up to 6 levels,
100 000 media files, 45 seconds; hidden folders are skipped and partial indexes are marked as such). The index is cached for six
hours per server and rebuilt on demand. Files are classified as movies or episodes, with show
title, season/episode and year taken from the file and folder names.

## Testing

| Test | Kind | What it proves |
| --- | --- | --- |
| `moviebox-ftp` tests (30: 19 unit, 11 against an in-process mock FTP server, `--features mock-server`) | Mocked server | Listing parsers (MLSD/UNIX/DOS), PASV/EPSV handling and the NAT rule, REST/SIZE fallbacks, bridge ranges, resume, retries, timeouts, auth errors |
| `ftp_probe` example + `android/scripts/ftp-test-server.py` | **Real server** (pyftpdlib) on loopback, plain FTP and FTPS with a self-signed certificate | Anonymous and authenticated login, wrong-password and certificate-pinning failures, encrypted FTPS, listing, episode classification, indexed search, ffprobe/ffmpeg seeking through the bridge on a real MP4, byte-exact range reads on a 256 MiB file, pause/resume download verified by SHA-256. Runs in the **Android Build** workflow |
| `FtpServerRepositoryTest` | Robolectric + real Room database file | Password encryption at rest, keep/clear/anonymous edits, Keystore-reset handling, cleartext warning rules |
| `SearchFanOutTest` | Pure Kotlin, virtual time | Concurrency limit, failure isolation, skip handling, cancellation |
| `FtpDestinationTest` | JVM | Path containment of server-supplied names |

Run the real-server check locally:

```sh
python3 -m venv /tmp/ftp-venv
/tmp/ftp-venv/bin/pip install "pyftpdlib==2.2.0" "pyopenssl==24.2.1" "cryptography==43.0.3"
/tmp/ftp-venv/bin/python android/scripts/ftp-test-server.py /tmp/ftp/root &   # needs ffmpeg + openssl
cd android/rust && cargo run -p moviebox-android --example ftp_probe -- 2121 2122 /tmp/ftp/root /tmp/ftp/work
```

Not covered: playback of FTP streams inside the app on a physical device, servers that only
offer active mode, and BDIX networks (see above).
