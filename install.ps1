param(
    [string]$Version = "",
    [string]$InstallDir = "",
    [switch]$Force,
    [switch]$DryRun,
    [switch]$NoModifyPath,
    [switch]$Uninstall,
    [switch]$Purge,
    [switch]$Quiet,
    [Alias("y")][switch]$Yes,
    [switch]$Help
)
if ($env:CI) { $Quiet = $true }
if (-not $InstallDir -and $env:MOVIEBOX_INSTALL_DIR) { $InstallDir = $env:MOVIEBOX_INSTALL_DIR }

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
} catch {}
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls13
} catch {}
Set-StrictMode -Version Latest

$AppName = "MovieBox-TUI"
$BinName = "moviebox-tui.exe"
$Repo = "mesamirh/MovieBox-Tui"
$DefaultInstallDir = Join-Path $env:LOCALAPPDATA "Programs\MovieBox-Tui\bin"
$script:HeaderPrinted = $false

if ($Help) {
    Write-Host @"
MovieBox-TUI Installer (Windows PowerShell)

USAGE:
    irm https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.ps1 | iex
    .\install.ps1 [OPTIONS]

OPTIONS:
    -Version <tag>       Install a specific version (e.g. v0.1.14)
    -InstallDir <path>   Install binary to a custom directory
    -Force               Reinstall even if already at the latest version
    -DryRun              Perform preflight checks without writing files
    -NoModifyPath        Do not modify User PATH environment variable
    -Uninstall           Uninstall MovieBox-TUI from your system
    -Purge               Remove user config, cache, data, and PATH entry (with -Uninstall)
    -Quiet               Only print errors and the final summary
    -Yes                 Answer yes to prompts (reinstall/update, close running app)
    -Help                Show this help message

ADVANCED ENVIRONMENT:
    MOVIEBOX_RELEASE_URL Download releases from this base URL instead of
                         GitHub (https, or http loopback for mirrors/tests)
    MOVIEBOX_INSTALL_DIR Same as -InstallDir

Running a downloaded copy of this file needs:
    powershell -ExecutionPolicy Bypass -File .\install.ps1
(the irm | iex one-liner above is unaffected by execution policy)
"@
    return
}

function Invoke-WithRetry {
    param([string]$Uri, [string]$OutFile, [switch]$Silent)
    $CurlExe = Get-Command "curl.exe" -ErrorAction SilentlyContinue
    $Attempt = 1
    while ($true) {
        try {
            if ($CurlExe) {
                if ($Quiet -or $Silent) {
                    & curl.exe -fsSL --retry 3 --connect-timeout 10 --speed-limit 1024 --speed-time 20 -o $OutFile $Uri
                } else {
                    & curl.exe -fSL --progress-bar --retry 3 --connect-timeout 10 --speed-limit 1024 --speed-time 20 -o $OutFile $Uri
                }
                if ($LASTEXITCODE -ne 0) { throw "curl.exe failed with exit code $LASTEXITCODE" }
            } else {
                Invoke-WebRequest -Uri $Uri -OutFile $OutFile -UseBasicParsing -TimeoutSec 180
            }
            return
        } catch {
            if ($Attempt -ge 3) { throw }
            $Attempt++
            Start-Sleep -Seconds $Attempt
        }
    }
}

$NoColor = [bool]$env:NO_COLOR
function Write-Step { param([string]$Message) if ($Quiet) { return }; if ($NoColor) { Write-Host "  > $Message" } else { Write-Host "  > " -ForegroundColor Cyan -NoNewline; Write-Host $Message } }
function Write-Success { param([string]$Message) if ($Quiet) { return }; if ($NoColor) { Write-Host "  + $Message" } else { Write-Host "  + " -ForegroundColor Green -NoNewline; Write-Host $Message } }
function Write-Warn { param([string]$Message) if ($NoColor) { Write-Host "  ! $Message" } else { Write-Host "  ! " -ForegroundColor Yellow -NoNewline; Write-Host $Message } }
function Write-Err { param([string]$Message) if ($NoColor) { Write-Host "  x $Message" } else { Write-Host "  x " -ForegroundColor Red -NoNewline; Write-Host $Message } }

if (-not $Version -and $env:MOVIEBOX_RELEASE_URL) { $Version = "local-test" }
if ($Version -and $Version[0] -ne "v" -and $Version -ne "local-test") {
    $Version = "v$Version"
}

$MirrorBaseUrl = $null
if ($env:MOVIEBOX_RELEASE_URL) {
    $MirrorUrl = $env:MOVIEBOX_RELEASE_URL.TrimEnd("/")
    if ($MirrorUrl -notmatch '^https://' -and $MirrorUrl -notmatch '^http://(127\.0\.0\.1|localhost)(:[0-9]+)?(/|$)') {
        throw "MOVIEBOX_RELEASE_URL must use https:// (loopback http allowed for local mirrors)."
    }
    $MirrorBaseUrl = $MirrorUrl
}

function Get-UserPathRaw {
    param([ref]$Kind)
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment")
    if (-not $key) { return "" }
    try {
        $raw = $key.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        try { $Kind.Value = $key.GetValueKind("Path") } catch { $Kind.Value = [Microsoft.Win32.RegistryValueKind]::ExpandString }
        return [string]$raw
    } finally {
        $key.Close()
    }
}

function Set-UserPathRaw {
    param([string]$NewPath, [Microsoft.Win32.RegistryValueKind]$ValueKind)
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
    if (-not $key) { return }
    try { $key.SetValue("Path", $NewPath, $ValueKind) } finally { $key.Close() }
}
function Broadcast-EnvironmentChange {
    try {
        if (-not ([System.Management.Automation.PSTypeName]'Win32.NativeMethods'.Type)) {
            Add-Type -Namespace Win32 -Name NativeMethods -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Auto)]
public static extern IntPtr SendMessageTimeout(
    IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam,
    uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@ -ErrorAction SilentlyContinue
        }
        [UIntPtr]$result = [UIntPtr]::Zero
        [Win32.NativeMethods]::SendMessageTimeout(
            [IntPtr]0xffff, 0x001A, [UIntPtr]::Zero, "Environment", 2, 5000, [ref]$result) | Out-Null
    } catch {}
}

function Add-ToUserPath {
    param([string]$Directory)
    $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
    $raw = Get-UserPathRaw -Kind ([ref]$kind)
    $segments = @($raw -split ";" | Where-Object { $_ })
    $normalizedSegments = @($segments | ForEach-Object { $_.TrimEnd("\").ToLowerInvariant() })
    if ($normalizedSegments -notcontains $Directory.TrimEnd("\").ToLowerInvariant()) {
        $joined = if ($raw.Trim()) { "$raw;$Directory" } else { $Directory }
        Set-UserPathRaw -NewPath $joined -ValueKind $kind
        Broadcast-EnvironmentChange
        $verifyKind = [Microsoft.Win32.RegistryValueKind]::ExpandString
        $rawAfter = Get-UserPathRaw -Kind ([ref]$verifyKind)
        $normalizedAfter = @($rawAfter -split ";" | Where-Object { $_ } | ForEach-Object { $_.TrimEnd("\").ToLowerInvariant() })
        if ($normalizedAfter -notcontains $Directory.TrimEnd("\").ToLowerInvariant()) {
            throw "Failed to persist PATH entry for $Directory in the User environment."
        }
        return $true
    }
    return $false
}

function Remove-FromUserPath {
    param([string[]]$Directories)
    $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
    $raw = Get-UserPathRaw -Kind ([ref]$kind)
    if (-not $raw) { return $false }
    $normalized = @($Directories | ForEach-Object { $_.TrimEnd("\").ToLowerInvariant() })
    $kept = @($raw -split ";" | Where-Object { $_ -and ($normalized -notcontains $_.TrimEnd("\").ToLowerInvariant()) })
    if ($kept.Count -eq @($raw -split ";" | Where-Object { $_ }).Count) { return $false }
    Set-UserPathRaw -NewPath ($kept -join ";") -ValueKind $kind
    Broadcast-EnvironmentChange
    return $true
}

function Print-Header {
    if ($Quiet -or $script:HeaderPrinted) { return }
    $script:HeaderPrinted = $true
    if ($NoColor) {
        Write-Host "`n  MovieBox-TUI Installer"
        Write-Host "  ----------------------`n"
    } else {
        Write-Host "`n  MovieBox-TUI Installer" -ForegroundColor Cyan
        Write-Host "  ----------------------`n" -ForegroundColor DarkGray
    }
}

function Do-Uninstall {
    Print-Header
    if ($DryRun) {
        Write-Step "[Dry Run] Would uninstall $AppName (no files will be removed)."
        return
    }
    Write-Step "Uninstalling $AppName..."

    if ($Purge) {
        Write-Step "Purge requested: config/data directories will also be removed."
    }

    $Found = $false
    $TargetDirs = @(
        $DefaultInstallDir,
        "$env:LOCALAPPDATA\MovieBox-Tui\bin"
    )
    if ($InstallDir) {
        $TargetDirs += $InstallDir
    }
    $Cmd = Get-Command "moviebox-tui" -ErrorAction SilentlyContinue
    if ($Cmd -and $Cmd.Source) {
        $TargetDirs += (Split-Path $Cmd.Source -Parent)
    }
    $TargetDirs = @($TargetDirs | Select-Object -Unique)

    foreach ($Dir in $TargetDirs) {
        $Exe = Join-Path $Dir $BinName
        if (Test-Path $Exe) {
            $RunningProcesses = Get-Process -Name "moviebox-tui" -ErrorAction SilentlyContinue
            if ($RunningProcesses) {
                $IsInteractive = [Environment]::UserInteractive -and (-not [Console]::IsInputRedirected)
                if ($IsInteractive -and -not $Yes) {
                    $Answer = Read-Host "  moviebox-tui is running. Kill it and uninstall? [y/N]"
                    if ($Answer -notmatch "^[Yy]") {
                        Write-Warn "Aborting uninstall; close moviebox-tui and retry."
                        return
                    }
                }
                $RunningProcesses | Stop-Process -Force
                Start-Sleep -Seconds 1
            }
            Remove-Item -Path $Exe -Force -ErrorAction SilentlyContinue
            Write-Success "Removed $Exe"
            $Found = $true
        }
        Remove-Item -Path (Join-Path $Dir "$BinName.old") -Force -ErrorAction SilentlyContinue
        Get-ChildItem -Path $Dir -Filter ".$BinName.new.*" -ErrorAction SilentlyContinue |
            Remove-Item -Force -ErrorAction SilentlyContinue
        Remove-Item -Path (Join-Path $Dir "moviebox_update_failed.txt") -Force -ErrorAction SilentlyContinue
        Remove-Item -Path (Join-Path $Dir "moviebox_update_helper.bat") -Force -ErrorAction SilentlyContinue
    }

    $RemovedPath = Remove-FromUserPath -Directories @($TargetDirs)
    if ($RemovedPath) {
        Write-Success "Removed stale entry from User PATH."
    }

    if ($Purge) {
        foreach ($PurgeDir in @("$env:APPDATA\moviebox-tui", "$env:LOCALAPPDATA\moviebox-tui")) {
            if ($PurgeDir -and (Test-Path $PurgeDir)) {
                Remove-Item -Path $PurgeDir -Recurse -Force -ErrorAction SilentlyContinue
                Write-Success "Purged $PurgeDir"
                $Found = $true
            }
        }
    }

    if ($Found) {
        Write-Success "$AppName was successfully uninstalled."
    } else {
        Write-Warn "No installed binary of $BinName was found."
    }
    return
}

if ($Uninstall) {
    Do-Uninstall
    return
}

Print-Header

try {
    $IsAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($IsAdmin) {
        Write-Warn "Running elevated: this installs to the administrator profile. For a normal per-user install, re-run from a non-elevated PowerShell."
    }
} catch {}

$Architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($Architecture -eq "ARM64") {
    $ArchiveName = "MovieBox_Windows_arm64.zip"
    $PlatformName = "Windows (arm64)"
} elseif ($Architecture -eq "AMD64") {
    $ArchiveName = "MovieBox_Windows_x64.zip"
    $PlatformName = "Windows (x64)"
} else {
    Write-Err "Unsupported Windows architecture: $Architecture"
    return
}

Write-Step "[1/4] Checking environment & resolving version..."

$TargetVersion = $Version
if (-not $TargetVersion) {
    try {
        $Request = [System.Net.WebRequest]::Create("https://github.com/$Repo/releases/latest")
        $Request.AllowAutoRedirect = $false
        $Response = $Request.GetResponse()
        $Location = $Response.Headers["Location"]
        if ($Location) {
            $TargetVersion = $Location.Split("/")[-1].Trim()
        }
        $Response.Close()
    } catch {
        try {
            $ReleaseJson = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "MovieBox-Installer" } -UseBasicParsing
            $TargetVersion = $ReleaseJson.tag_name.Trim()
        } catch {
            Write-Err "Failed to contact GitHub for latest release. Please check your internet connection."
            return
        }
    }
}

if (-not $TargetVersion) {
    Write-Err "Could not resolve latest release version from GitHub."
    return
}

Write-Success "[1/4] $PlatformName ($TargetVersion)"

$EffectiveInstallDir = if ($InstallDir) { $InstallDir } else { $DefaultInstallDir }
$ExePath = Join-Path $EffectiveInstallDir $BinName

if (Test-Path $ExePath) {
    if (-not $Force) {
        $IsInteractive = [Environment]::UserInteractive -and (-not [Console]::IsInputRedirected)
        if ($IsInteractive -and -not $Yes -and -not $DryRun -and -not $Quiet) {
            Write-Host ""
            Write-Warn "$AppName is already installed at $ExePath"
            Write-Host "  Choose an action: [1] Reinstall  [2] Uninstall  [3] Exit"
            $Choice = Read-Host "  Enter choice [1-3] (default 3)"
            if ($Choice -eq "2") {
                Do-Uninstall
                return
            } elseif ($Choice -ne "1") {
                Write-Success "No changes made. Exiting."
                return
            }
        } elseif (-not $Yes) {
            try {
                $CurrentVerOutput = (& $ExePath --version 2>&1 | Out-String)
                if ($CurrentVerOutput -match "moviebox-tui\s+([\d\.]+)") {
                    $CurrentVer = "v" + $matches[1]
                    if ($CurrentVer -eq $TargetVersion) {
                        Write-Success "MovieBox-TUI $TargetVersion is already installed at $ExePath. Use -Force to reinstall."
                        return
                    }
                }
            } catch {}
        }
    }
}

if ($DryRun) {
    Write-Success "[Dry Run] Target package: $ArchiveName"
    Write-Success "[Dry Run] Target install path: $ExePath"
    Write-Success "[Dry Run] All preflight checks passed."
    return
}

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("moviebox-tui-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

$ZipFile = Join-Path $TempDir $ArchiveName
$ChecksumFile = Join-Path $TempDir "SHA256SUMS"
if ($MirrorBaseUrl) {
    $BaseUrl = $MirrorBaseUrl
} else {
    $BaseUrl = "https://github.com/$Repo/releases/download/$TargetVersion"
}
$Url = "$BaseUrl/$ArchiveName"
$StagedExe = $null
$BackupVerified = $false

try {
    Write-Step "[2/4] Downloading $ArchiveName..."
    Invoke-WithRetry -Uri $Url -OutFile $ZipFile
    Invoke-WithRetry -Uri "$BaseUrl/SHA256SUMS" -OutFile $ChecksumFile -Silent
    $ChecksumSigFile = Join-Path $TempDir "SHA256SUMS.sig"
    Invoke-WithRetry -Uri "$BaseUrl/SHA256SUMS.sig" -OutFile $ChecksumSigFile -Silent
    try { Unblock-File -Path $ZipFile -ErrorAction SilentlyContinue } catch {}
    Write-Success "[2/4] Downloaded $ArchiveName"

    Write-Step "[3/4] Verifying checksum and release signature..."
    $ChecksumLine = Get-Content $ChecksumFile | Where-Object { $_ -match "\s+$([regex]::Escape($ArchiveName))$" } | Select-Object -First 1
    if (-not $ChecksumLine) {
        throw "Release checksum is missing for $ArchiveName."
    }
    $ExpectedHash = ($ChecksumLine -split "\s+")[0].Trim().ToUpper()
    $ActualHash = (Get-FileHash -Path $ZipFile -Algorithm SHA256).Hash.Trim().ToUpper()
    if ($ActualHash -ne $ExpectedHash) {
        throw "Checksum verification failed."
    }
    if (-not $env:MOVIEBOX_RELEASE_URL) {
        if (-not (Select-String -Path $ChecksumFile -SimpleMatch "# release $TargetVersion" -Quiet)) {
            throw "Signed checksums are not bound to $TargetVersion; refusing to install."
        }
    }

    function Find-UsableOpenSsl {
        $Candidates = @()
        $Cmd = Get-Command openssl -ErrorAction SilentlyContinue
        if ($Cmd) { $Candidates += $Cmd.Source }
        foreach ($Root in @($env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:LOCALAPPDATA)) {
            if (-not $Root) { continue }
            $Candidates += @(
                (Join-Path $Root "Git\usr\bin\openssl.exe"),
                (Join-Path $Root "OpenSSL-Win64\bin\openssl.exe"),
                (Join-Path $Root "OpenSSL-Win64-ARM\bin\openssl.exe"),
                (Join-Path $Root "OpenSSL\bin\openssl.exe"),
                (Join-Path $Root "Programs\OpenSSL-Win64\bin\openssl.exe"),
                (Join-Path $Root "Programs\OpenSSL-Win64-ARM\bin\openssl.exe")
            )
        }
        foreach ($Candidate in $Candidates) {
            if ($Candidate -and (Test-Path $Candidate)) {
                $Ver = & $Candidate version 2>$null
                if ($Ver -match '^OpenSSL ') { return $Candidate }
            }
        }
        return $null
    }

    $Openssl = Find-UsableOpenSsl
    if (-not $Openssl) {
        $Winget = Get-Command winget -ErrorAction SilentlyContinue
        $IsInteractive = [Environment]::UserInteractive -and (-not [Console]::IsInputRedirected)
        if ($Winget -and ($Yes -or ($IsInteractive -and -not $Quiet))) {
            $DoInstall = $Yes
            if (-not $DoInstall) {
                if ($NoColor) {
                    Write-Host "  OpenSSL 3+ is required to verify the release signature."
                } else {
                    Write-Host "  OpenSSL 3+ is required to verify the release signature." -ForegroundColor Yellow
                }
                $Ans = Read-Host "  Install ShiningLight.OpenSSL.Light via winget now? [Y/n]"
                $DoInstall = [string]::IsNullOrWhiteSpace($Ans) -or $Ans -match '^[Yy]'
            }
            if ($DoInstall) {
                Write-Step "Installing OpenSSL via winget..."
                & winget install -e --id ShiningLight.OpenSSL.Light --source winget --silent --accept-package-agreements --accept-source-agreements *> $null
                $WingetExit = $LASTEXITCODE
                $MachinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
                $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
                $env:PATH = @($MachinePath, $UserPath, $env:PATH) -join ";"
                $Openssl = Find-UsableOpenSsl
                if ($Openssl) {
                    Write-Success "Installed OpenSSL"
                } elseif ($WingetExit -ne 0) {
                    Write-Warn "OpenSSL installation did not finish (winget exit $WingetExit)."
                }
            }
        }
    }
    if ($Openssl) {
        $PubKeyPath = Join-Path $TempDir "pub.pem"
        @(
            "-----BEGIN PUBLIC KEY-----",
            "MCowBQYDK2VwAyEAlkMco1qVCU7q0MvdwoyourWFww2SSh2pFo6+IktBtfw=",
            "-----END PUBLIC KEY-----"
        ) | Set-Content -Path $PubKeyPath -Encoding Ascii
        $SigRaw = Join-Path $TempDir "sig.raw"
        & $Openssl enc -base64 -d -A -in $ChecksumSigFile -out $SigRaw
        if ($LASTEXITCODE -ne 0) { throw "Release signature is not valid base64." }
        & $Openssl pkeyutl -verify -rawin -pubin -inkey $PubKeyPath -in $ChecksumFile -sigfile $SigRaw
        if ($LASTEXITCODE -ne 0) { throw "Release signature verification failed." }
        Write-Success "[3/4] Verified checksum and signature"
    } else {
        throw "openssl (OpenSSL 3) is required to verify the release signature; refusing to install unverified. Install OpenSSL (e.g. 'winget install ShiningLight.OpenSSL.Light' or Git for Windows), add it to PATH, and re-run."
    }

    Write-Step "[4/4] Installing binary to $EffectiveInstallDir..."
    if (-not $Quiet) {
        if ($NoColor) {
            Write-Host "  (Antivirus may pause briefly while scanning the new binary.)"
        } else {
            Write-Host "  (Antivirus may pause briefly while scanning the new binary.)" -ForegroundColor DarkGray
        }
    }
    if (-not (Test-Path $EffectiveInstallDir)) {
        New-Item -ItemType Directory -Force -Path $EffectiveInstallDir | Out-Null
    }

    Expand-Archive -Path $ZipFile -DestinationPath $TempDir -Force
    $ExtractedExe = Join-Path $TempDir $BinName
    if (-not (Test-Path $ExtractedExe)) {
        throw "Binary not found in archive."
    }

    try { Unblock-File -Path $ExtractedExe -ErrorAction SilentlyContinue } catch {}
    # Prove the new binary before touching the installed one or any
    # running process.
    try {
        & $ExtractedExe --version 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "Extracted binary failed its smoke test (exit code $LASTEXITCODE)."
        }
    } catch {
        throw "Extracted binary failed its smoke test: $_"
    }

    $StagedExe = Join-Path $EffectiveInstallDir ".$BinName.new.$PID"
    Copy-Item -Path $ExtractedExe -Destination $StagedExe -Force

    $RunningProcesses = Get-Process -Name "moviebox-tui" -ErrorAction SilentlyContinue
    if ($RunningProcesses) {
        $IsInteractive = [Environment]::UserInteractive -and (-not [Console]::IsInputRedirected)
        if ($IsInteractive -and -not $Force -and -not $Yes) {
            $Answer = Read-Host "  moviebox-tui is running; updating will close it. Close it now? [y/N]"
            if ($Answer -notmatch "^[Yy]") {
                throw "moviebox-tui is running; close it and retry."
            }
        }
        $RunningProcesses | Stop-Process -Force
        # Wait until the exe is actually gone (AV/indexer can hold the lock
        # past process exit); only then is replacing it safe.
        $WaitDeadline = (Get-Date).AddSeconds(15)
        while ((Get-Process -Name "moviebox-tui" -ErrorAction SilentlyContinue) -and
               ((Get-Date) -lt $WaitDeadline)) {
            Start-Sleep -Milliseconds 250
        }
        if (Get-Process -Name "moviebox-tui" -ErrorAction SilentlyContinue) {
            throw "moviebox-tui is still running and locking the executable; close it and retry."
        }
    }

    $BackupVerified = $false
    if (Test-Path $ExePath) {
        # Remove any stale backup first, then verify ours by size so a
        # failed copy can never restore a previous install's binary.
        Remove-Item "$ExePath.old" -Force -ErrorAction SilentlyContinue
        Copy-Item -Path $ExePath -Destination "$ExePath.old" -Force
        $BackupVerified = (Test-Path "$ExePath.old") -and
            ((Get-Item "$ExePath.old").Length -eq (Get-Item $ExePath).Length)
        if (-not $BackupVerified) {
            throw "Failed to back up the current binary; aborting install."
        }
    }
    Move-Item -Path $StagedExe -Destination $ExePath -Force
    try { Unblock-File -Path $ExePath -ErrorAction SilentlyContinue } catch {}
    try {
        $InstalledHash = (Get-FileHash -Path $ExePath -Algorithm SHA256).Hash.Trim().ToUpper()
        $ExtractedHash = (Get-FileHash -Path $ExtractedExe -Algorithm SHA256).Hash.Trim().ToUpper()
        if ($InstalledHash -ne $ExtractedHash) {
            throw "Installed binary does not match the verified download (antivirus interference?)."
        }
        & $ExePath --version 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "Installed binary failed its smoke test (exit code $LASTEXITCODE)."
        }
    } catch {
        if ($BackupVerified -and (Test-Path "$ExePath.old")) {
            Copy-Item -Path "$ExePath.old" -Destination $ExePath -Force -ErrorAction SilentlyContinue
            Write-Warn "Restored previous binary from $ExePath.old"
        }
        throw "Installed binary failed its smoke test: $_"
    }
    Write-Success "[4/4] Installed binary"
} catch {
    Remove-Item $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    Write-Err "Installation failed: $_"
    return
} finally {
    Remove-Item $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    if ($StagedExe -and (Test-Path $StagedExe)) {
        Remove-Item $StagedExe -Force -ErrorAction SilentlyContinue
    }
}

$PathModified = $false
$SessionHadPath = (@($env:PATH -split ";") | ForEach-Object { $_.TrimEnd("\").ToLowerInvariant() }) -contains $EffectiveInstallDir.TrimEnd("\").ToLowerInvariant()
if (-not $NoModifyPath) {
    if (Add-ToUserPath -Directory $EffectiveInstallDir) {
        $PathModified = $true
    }
    if (@($env:PATH -split ";") -notcontains $EffectiveInstallDir.TrimEnd("\")) {
        $env:PATH = "$env:PATH;$EffectiveInstallDir"
    }
}

$PlayerDetected = ""
if ((Get-Command "mpv" -ErrorAction SilentlyContinue) -or (Test-Path "C:\Program Files\mpv\mpv.exe") -or (Test-Path "C:\Program Files\MPV Player\mpv.exe") -or (Test-Path "C:\mpv\mpv.exe") -or (Test-Path "$env:LOCALAPPDATA\Programs\mpv\mpv.exe")) {
    $PlayerDetected = "mpv"
} elseif ((Get-Command "vlc" -ErrorAction SilentlyContinue) -or (Test-Path "C:\Program Files\VideoLAN\VLC\vlc.exe") -or (Test-Path "C:\Program Files (x86)\VideoLAN\VLC\vlc.exe") -or (Test-Path "$env:LOCALAPPDATA\Programs\VLC\vlc.exe")) {
    $PlayerDetected = "VLC"
}

function Write-Kv {
    param([string]$Label, [string]$Value, [string]$Color = "")
    $padded = $Label.PadRight(9)
    if ($NoColor) {
        Write-Host "  $padded$Value"
    } else {
        Write-Host "  $padded" -ForegroundColor DarkGray -NoNewline
        if ($Color) {
            Write-Host $Value -ForegroundColor $Color
        } else {
            Write-Host $Value
        }
    }
}

Write-Host ""
Write-Kv "Binary" $ExePath

if ($PlayerDetected) {
    Write-Kv "Player" "$PlayerDetected (ready)" "Green"
} else {
    Write-Kv "Player" "None detected (mpv or VLC recommended)" "Cyan"
}

if ($PathModified) {
    Write-Kv "Shell" "PATH updated in User Environment" "Magenta"
}

if ($SessionHadPath) {
    Write-Kv "Run" "moviebox-tui" "Green"
}
Write-Host ""

if (-not $PlayerDetected) {
    $msg = "  [i] Note: A media player (mpv or VLC) is recommended for video playback.`n"
    if ($NoColor) { Write-Host $msg } else { Write-Host $msg -ForegroundColor Cyan }
}

if (-not $SessionHadPath -and -not $NoModifyPath) {
    $line1 = "  [i] This terminal session does not have the install directory on PATH yet."
    $line2 = "      Open a NEW terminal window, or run the binary directly:"
    if ($NoColor) {
        Write-Host $line1
        Write-Host $line2
    } else {
        Write-Host $line1 -ForegroundColor Cyan
        Write-Host $line2 -ForegroundColor Cyan
    }
    Write-Host "      & `"$ExePath`"`n"
}
