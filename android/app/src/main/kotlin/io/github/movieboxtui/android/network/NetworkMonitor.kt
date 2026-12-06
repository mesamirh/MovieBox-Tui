package io.github.movieboxtui.android.network

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.data.repo.CatalogRepository
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.settings.SettingsRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

enum class Reachability { UNKNOWN, CHECKING, REACHABLE, UNREACHABLE }

data class BdixUiState(
    val circleFtp: Reachability = Reachability.UNKNOWN,
    val dhakaFlix: Reachability = Reachability.UNKNOWN,
    val checkedAtMillis: Long? = null,
    val onWifi: Boolean = false,
    val lastMessage: String? = null,
)

/**
 * Watches the default network and re-checks BDIX reachability when it changes.
 *
 * Probes run at startup, after a network change (debounced so flapping connections do not
 * cause repeated probes) and on demand from Settings → Network — never on a timer. Being on
 * Wi-Fi, or in Bangladesh, does not imply BDIX access, so every network is probed.
 */
class NetworkMonitor(
    private val context: Context,
    private val core: MovieBoxCore,
    private val settings: SettingsRepository,
    private val catalog: CatalogRepository,
    private val scope: CoroutineScope,
) {
    private val _bdix = MutableStateFlow(BdixUiState())
    val bdix: StateFlow<BdixUiState> = _bdix.asStateFlow()
    private val _online = MutableStateFlow(true)
    val online: StateFlow<Boolean> = _online.asStateFlow()

    private var current: Network? = null
    private var probeJob: Job? = null
    private var started = false

    fun start() {
        if (started) return
        started = true
        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return
        runCatching {
            manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    _online.value = true
                    if (network != current) {
                        current = network
                        val wifi = manager.getNetworkCapabilities(network)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
                        _bdix.update { it.copy(onWifi = wifi) }
                        schedule(delayMs = NETWORK_SETTLE_MS, manual = false)
                    }
                }

                override fun onLost(network: Network) {
                    if (network == current) {
                        current = null
                        _online.value = false
                        probeJob?.cancel()
                        _bdix.update { BdixUiState(lastMessage = "No network connection.") }
                    }
                }
            })
        }
    }

    /** Settings → Network → Re-check BDIX. */
    fun recheck() = schedule(delayMs = 0, manual = true)

    private fun schedule(delayMs: Long, manual: Boolean) {
        probeJob?.cancel()
        probeJob = scope.launch {
            delay(delayMs)
            if (!manual && !settings.current().autoProbeBdix) return@launch
            _bdix.update { it.copy(circleFtp = Reachability.CHECKING, dhakaFlix = Reachability.CHECKING) }
            attempt { core.probeBdix(PROBE_TIMEOUT_MS) }
                .onSuccess { status ->
                    _bdix.update {
                        it.copy(
                            circleFtp = if (status.circleftpReachable) Reachability.REACHABLE else Reachability.UNREACHABLE,
                            dhakaFlix = if (status.dhakaflixReachable) Reachability.REACHABLE else Reachability.UNREACHABLE,
                            checkedAtMillis = System.currentTimeMillis(),
                            lastMessage = if (status.newlyEnabled.isNotEmpty()) "BDIX network detected: providers enabled." else null,
                        )
                    }
                    if (status.newlyEnabled.isNotEmpty()) attempt { catalog.refreshProviders() }
                }
                .onFailure {
                    _bdix.update { s -> s.copy(circleFtp = Reachability.UNKNOWN, dhakaFlix = Reachability.UNKNOWN, lastMessage = "BDIX check failed.") }
                }
        }
    }

    private companion object {
        const val NETWORK_SETTLE_MS = 3_000L
        const val PROBE_TIMEOUT_MS = 3_000u
    }
}
