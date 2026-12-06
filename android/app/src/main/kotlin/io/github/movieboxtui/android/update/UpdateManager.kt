package io.github.movieboxtui.android.update

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.pm.PackageInfoCompat
import io.github.movieboxtui.android.BuildConfig
import io.github.movieboxtui.core.ffi.AppRelease
import io.github.movieboxtui.core.ffi.AppUpdateSource
import io.github.movieboxtui.core.ffi.DownloadControl
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.core.ffi.sha256File
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.io
import io.github.movieboxtui.data.repo.userMessage
import io.github.movieboxtui.data.settings.SettingsRepository
import io.github.movieboxtui.data.settings.UpdateChannel
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean

sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data object UpToDate : UpdateState
    data class Available(val release: AppRelease) : UpdateState
    data class Downloading(val release: AppRelease, val fraction: Float) : UpdateState
    data class Ready(val release: AppRelease, val apk: File) : UpdateState
    data object WaitingForUser : UpdateState
    data class Failed(val message: String, val recovery: String? = null) : UpdateState
}

/**
 * Optional in-app updates for sideloaded installs. Never installs silently: Android shows its
 * own confirmation, and nothing is installed unless the APK is this app (same package),
 * newer, signed with a certificate the installed app already trusts, and matches the
 * SHA-256 published in the release metadata.
 */
class UpdateManager(
    private val context: Context,
    private val core: MovieBoxCore,
    private val settings: SettingsRepository,
) {
    private val _state = MutableStateFlow<UpdateState>(UpdateState.Idle)
    val state: StateFlow<UpdateState> = _state.asStateFlow()
    val enabled: Boolean get() = BuildConfig.SELF_UPDATE_ENABLED
    private val updatesDir get() = File(context.filesDir, "updates")

    private fun source(beta: Boolean) = AppUpdateSource(BuildConfig.UPDATE_OWNER, BuildConfig.UPDATE_REPO, BuildConfig.UPDATE_TAG_PREFIX, beta)

    private val autoChecked = AtomicBoolean(false)
    private val _prompt = MutableStateFlow<AppRelease?>(null)

    /** A release found by the automatic check that the user has not responded to yet. */
    val prompt: StateFlow<AppRelease?> = _prompt.asStateFlow()

    /** At most once per process and once a day, and only when the user left it enabled. */
    suspend fun maybeAutoCheck() {
        if (!enabled || !autoChecked.compareAndSet(false, true)) return
        val s = settings.current()
        if (!s.autoCheckUpdates || System.currentTimeMillis() - s.lastUpdateCheckMillis < DAY_MS) return
        check(manual = false)
        (_state.value as? UpdateState.Available)?.let { _prompt.value = it.release }
    }

    fun dismissPrompt() {
        _prompt.value = null
    }

    suspend fun check(manual: Boolean) {
        if (!enabled) {
            _state.value = UpdateState.Failed("Debug builds don't update themselves. Install a release build to get updates.")
            return
        }
        _state.value = UpdateState.Checking
        val s = settings.current()
        attempt {
            core.checkAppUpdate(
                source(s.updateChannel == UpdateChannel.BETA),
                context.packageName,
                installedVersionCode().toULong(),
                Build.VERSION.SDK_INT.toUInt(),
                Build.SUPPORTED_ABIS.firstOrNull() ?: "arm64-v8a",
            )
        }.onSuccess { release ->
            settings.update { it.copy(lastUpdateCheckMillis = System.currentTimeMillis()) }
            _state.value = when {
                release == null -> UpdateState.UpToDate
                !manual && release.versionName == s.skippedUpdateVersion -> UpdateState.Idle
                else -> UpdateState.Available(release)
            }
        }.onFailure { e -> _state.value = if (manual) UpdateState.Failed(e.userMessage()) else UpdateState.Idle }
    }

    suspend fun skip(release: AppRelease) {
        settings.update { it.copy(skippedUpdateVersion = release.versionName) }
        _prompt.value = null
        _state.value = UpdateState.Idle
    }

    suspend fun download(release: AppRelease) = coroutineScope {
        val dir = updatesDir.apply { mkdirs() }
        dir.listFiles()?.forEach { it.delete() }
        val target = File(dir, release.apkName.replace(Regex("[^A-Za-z0-9._-]"), "_"))
        val control = DownloadControl()
        _state.value = UpdateState.Downloading(release, 0f)
        val ticker: Job = launch {
            while (isActive) {
                delay(500)
                val snap = control.snapshot()
                val total = snap.totalBytes?.toFloat() ?: release.apkSize.toFloat()
                _state.value = UpdateState.Downloading(release, if (total > 0) snap.downloadedBytes.toFloat() / total else 0f)
            }
        }
        attempt { core.downloadAppUpdate(release, target.absolutePath, control) }
            .onSuccess { path ->
                ticker.cancel()
                val problem = io { verifyApk(File(path), release) }
                _state.value = if (problem == null) {
                    UpdateState.Ready(release, File(path))
                } else {
                    File(path).delete()
                    UpdateState.Failed(problem, RECOVERY)
                }
            }
            .onFailure { e ->
                ticker.cancel()
                _state.value = UpdateState.Failed(e.userMessage(), RECOVERY)
            }
    }

    /** Whether Android lets this app request installs (Settings → Install unknown apps). */
    fun canInstall(): Boolean = context.packageManager.canRequestPackageInstalls()

    fun installPermissionIntent(): Intent =
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /** Hands the verified APK to Android's package installer (user confirmation required). */
    suspend fun install(ready: UpdateState.Ready) {
        val problem = io { verifyApk(ready.apk, ready.release) }
        if (problem != null) {
            _state.value = UpdateState.Failed(problem, RECOVERY)
            return
        }
        attempt {
            io {
                val installer = context.packageManager.packageInstaller
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                    setAppPackageName(context.packageName)
                    setSize(ready.apk.length())
                }
                val sessionId = installer.createSession(params)
                installer.openSession(sessionId).use { session ->
                    session.openWrite("base.apk", 0, ready.apk.length()).use { out ->
                        ready.apk.inputStream().use { it.copyTo(out, 1 shl 20) }
                        session.fsync(out)
                    }
                    val status = PendingIntent.getBroadcast(
                        context,
                        sessionId,
                        Intent(context, UpdateStatusReceiver::class.java).setPackage(context.packageName),
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
                    )
                    session.commit(status.intentSender)
                }
            }
        }.onSuccess { _state.value = UpdateState.WaitingForUser }
            .onFailure { e -> _state.value = UpdateState.Failed(e.userMessage(), RECOVERY) }
    }

    fun reportInstallFailure(message: String) {
        _state.value = UpdateState.Failed(message, RECOVERY)
    }

    fun reset() {
        _state.value = UpdateState.Idle
    }

    /** Returns a problem description, or null when the APK is safe to offer for install. */
    fun verifyApk(apk: File, release: AppRelease): String? {
        if (!apk.exists()) return "The downloaded update is missing."
        val digest = runCatching { sha256File(apk.absolutePath) }.getOrNull()
        if (digest == null || !digest.equals(release.apkSha256, ignoreCase = true)) return "The update failed its integrity check."
        val pm = context.packageManager
        val archive = archiveInfo(pm, apk) ?: return "The download is not a valid Android package."
        if (archive.packageName != context.packageName) return "The update is for a different app (${archive.packageName})."
        if (PackageInfoCompat.getLongVersionCode(archive) <= installedVersionCode()) return "The update is not newer than the installed version."
        val newCerts = certificateDigests(archive)
        val installedCerts = certificateDigests(installedInfo(pm))
        if (newCerts.isEmpty() || newCerts.intersect(installedCerts).isEmpty()) {
            return "The update is signed with a different key than this app. It was not installed."
        }
        val published = release.signingCertSha256.map { it.lowercase() }.toSet()
        if (published.isNotEmpty() && newCerts.intersect(published).isEmpty()) {
            return "The update's certificate does not match the published release information."
        }
        return null
    }

    private fun installedVersionCode(): Long =
        PackageInfoCompat.getLongVersionCode(installedInfo(context.packageManager))

    @Suppress("DEPRECATION")
    private fun installedInfo(pm: PackageManager): PackageInfo =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            pm.getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
        } else {
            pm.getPackageInfo(context.packageName, PackageManager.GET_SIGNATURES)
        }

    @Suppress("DEPRECATION")
    private fun archiveInfo(pm: PackageManager, apk: File): PackageInfo? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            pm.getPackageArchiveInfo(apk.absolutePath, PackageManager.GET_SIGNING_CERTIFICATES)
        } else {
            pm.getPackageArchiveInfo(apk.absolutePath, PackageManager.GET_SIGNATURES)
        }

    @Suppress("DEPRECATION")
    private fun certificateDigests(info: PackageInfo): Set<String> {
        val signatures = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val signing = info.signingInfo ?: return emptySet()
            // The certificate history allows rotated keys (APK signature scheme v3).
            if (signing.hasMultipleSigners()) signing.apkContentsSigners else signing.signingCertificateHistory
        } else {
            info.signatures
        } ?: return emptySet()
        return signatures.map { sig ->
            MessageDigest.getInstance("SHA-256").digest(sig.toByteArray()).joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    companion object {
        private const val DAY_MS = 24L * 60 * 60 * 1000
        const val RECOVERY =
            "Your installed app and data are untouched. You can retry, or download the APK from the project's " +
                "Releases page and install it manually; Android only accepts updates signed with the same key, " +
                "so never uninstall first — that would delete your library."
    }
}
