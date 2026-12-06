package io.github.movieboxtui.data.settings

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.floatPreferencesKey
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

enum class QualityPreference(val maxHeight: Int?) {
    AUTO(null), P2160(2160), P1080(1080), P720(720), P480(480), P360(360)
}

enum class ThemeMode { DARK, AMOLED, SYSTEM }

enum class DownloadLocation {
    /** App-specific external storage: no permission needed, survives updates, removed on uninstall. */
    APP_STORAGE,

    /** Copied into the shared Movies collection via MediaStore when complete. */
    MOVIES_COLLECTION,

    /** Copied into a folder the user picked with the Storage Access Framework. */
    CUSTOM_FOLDER,
}

enum class UpdateChannel { STABLE, BETA }

/** How the video fills the screen (MX Player style). */
enum class VideoFit {
    /** Whole picture visible, black bars where the shapes differ. */
    FIT,

    /** Fills the screen, picture stretched to its shape. */
    STRETCH,

    /** Fills the screen, edges cropped, proportions kept. */
    CROP,
}

/** Android-only preferences. Settings shared with the TUI live in the Rust `config.json`. */
data class AppSettings(
    val defaultQuality: QualityPreference = QualityPreference.P1080,
    val subtitleLanguage: String = "en",
    val subtitlesByDefault: Boolean = true,
    val defaultPlaybackSpeed: Float = 1.0f,
    val autoPlayNextEpisode: Boolean = true,
    val resumePlayback: Boolean = true,
    val preferExternalPlayer: Boolean = false,
    val downloadLocation: DownloadLocation = DownloadLocation.APP_STORAGE,
    val customDownloadTreeUri: String? = null,
    val downloadConcurrency: Int = 2,
    val downloadOnWifiOnly: Boolean = false,
    val theme: ThemeMode = ThemeMode.DARK,
    val autoCheckUpdates: Boolean = true,
    val updateChannel: UpdateChannel = UpdateChannel.STABLE,
    val lastUpdateCheckMillis: Long = 0,
    val skippedUpdateVersion: String? = null,
    val autoProbeBdix: Boolean = true,
    val videoFit: VideoFit = VideoFit.FIT,
)

private val Context.settingsStore: DataStore<Preferences> by preferencesDataStore(name = "app_settings")

class SettingsRepository(private val store: DataStore<Preferences>) {
    constructor(context: Context) : this(context.applicationContext.settingsStore)

    val settings: Flow<AppSettings> = store.data.map(::fromPreferences)

    suspend fun current(): AppSettings = settings.first()

    suspend fun update(transform: (AppSettings) -> AppSettings) {
        store.edit { prefs ->
            val updated = transform(fromPreferences(prefs))
            prefs[Keys.quality] = updated.defaultQuality.name
            prefs[Keys.subtitleLanguage] = updated.subtitleLanguage
            prefs[Keys.subtitlesByDefault] = updated.subtitlesByDefault
            prefs[Keys.speed] = updated.defaultPlaybackSpeed
            prefs[Keys.autoNext] = updated.autoPlayNextEpisode
            prefs[Keys.resume] = updated.resumePlayback
            prefs[Keys.externalPlayer] = updated.preferExternalPlayer
            prefs[Keys.downloadLocation] = updated.downloadLocation.name
            if (updated.customDownloadTreeUri != null) {
                prefs[Keys.customTree] = updated.customDownloadTreeUri
            } else {
                prefs.remove(Keys.customTree)
            }
            prefs[Keys.concurrency] = updated.downloadConcurrency.coerceIn(1, 3)
            prefs[Keys.wifiOnly] = updated.downloadOnWifiOnly
            prefs[Keys.theme] = updated.theme.name
            prefs[Keys.autoUpdates] = updated.autoCheckUpdates
            prefs[Keys.updateChannel] = updated.updateChannel.name
            prefs[Keys.lastUpdateCheck] = updated.lastUpdateCheckMillis
            if (updated.skippedUpdateVersion != null) {
                prefs[Keys.skippedVersion] = updated.skippedUpdateVersion
            } else {
                prefs.remove(Keys.skippedVersion)
            }
            prefs[Keys.autoProbeBdix] = updated.autoProbeBdix
            prefs[Keys.videoFit] = updated.videoFit.name
        }
    }

    private fun fromPreferences(prefs: Preferences): AppSettings {
        val defaults = AppSettings()
        return AppSettings(
            defaultQuality = enumOr(prefs[Keys.quality], defaults.defaultQuality),
            subtitleLanguage = prefs[Keys.subtitleLanguage] ?: defaults.subtitleLanguage,
            subtitlesByDefault = prefs[Keys.subtitlesByDefault] ?: defaults.subtitlesByDefault,
            defaultPlaybackSpeed = prefs[Keys.speed] ?: defaults.defaultPlaybackSpeed,
            autoPlayNextEpisode = prefs[Keys.autoNext] ?: defaults.autoPlayNextEpisode,
            resumePlayback = prefs[Keys.resume] ?: defaults.resumePlayback,
            preferExternalPlayer = prefs[Keys.externalPlayer] ?: defaults.preferExternalPlayer,
            downloadLocation = enumOr(prefs[Keys.downloadLocation], defaults.downloadLocation),
            customDownloadTreeUri = prefs[Keys.customTree],
            downloadConcurrency = (prefs[Keys.concurrency] ?: defaults.downloadConcurrency).coerceIn(1, 3),
            downloadOnWifiOnly = prefs[Keys.wifiOnly] ?: defaults.downloadOnWifiOnly,
            theme = enumOr(prefs[Keys.theme], defaults.theme),
            autoCheckUpdates = prefs[Keys.autoUpdates] ?: defaults.autoCheckUpdates,
            updateChannel = enumOr(prefs[Keys.updateChannel], defaults.updateChannel),
            lastUpdateCheckMillis = prefs[Keys.lastUpdateCheck] ?: defaults.lastUpdateCheckMillis,
            skippedUpdateVersion = prefs[Keys.skippedVersion],
            autoProbeBdix = prefs[Keys.autoProbeBdix] ?: defaults.autoProbeBdix,
            videoFit = enumOr(prefs[Keys.videoFit], defaults.videoFit),
        )
    }

    private inline fun <reified E : Enum<E>> enumOr(name: String?, fallback: E): E =
        name?.let { runCatching { enumValueOf<E>(it) }.getOrNull() } ?: fallback

    private object Keys {
        val quality = stringPreferencesKey("default_quality")
        val subtitleLanguage = stringPreferencesKey("subtitle_language")
        val subtitlesByDefault = booleanPreferencesKey("subtitles_by_default")
        val speed = floatPreferencesKey("default_playback_speed")
        val autoNext = booleanPreferencesKey("auto_play_next")
        val resume = booleanPreferencesKey("resume_playback")
        val externalPlayer = booleanPreferencesKey("prefer_external_player")
        val downloadLocation = stringPreferencesKey("download_location")
        val customTree = stringPreferencesKey("custom_download_tree_uri")
        val concurrency = intPreferencesKey("download_concurrency")
        val wifiOnly = booleanPreferencesKey("download_wifi_only")
        val theme = stringPreferencesKey("theme")
        val autoUpdates = booleanPreferencesKey("auto_check_updates")
        val updateChannel = stringPreferencesKey("update_channel")
        val lastUpdateCheck = longPreferencesKey("last_update_check")
        val skippedVersion = stringPreferencesKey("skipped_update_version")
        val autoProbeBdix = booleanPreferencesKey("auto_probe_bdix")
        val videoFit = stringPreferencesKey("video_fit")
    }
}
