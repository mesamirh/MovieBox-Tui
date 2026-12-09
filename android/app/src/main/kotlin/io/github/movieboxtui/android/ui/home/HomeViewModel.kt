package io.github.movieboxtui.android.ui.home

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.movieboxtui.android.AppContainer
import io.github.movieboxtui.core.ffi.FavoriteEntry
import io.github.movieboxtui.core.ffi.HistoryEntry
import io.github.movieboxtui.core.ffi.HomeSection
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.userMessage
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class HomeUiState(
    val loading: Boolean = true,
    val refreshing: Boolean = false,
    val sections: List<HomeSection> = emptyList(),
    val error: String? = null,
)

class HomeViewModel(private val container: AppContainer) : ViewModel() {
    private val _state = MutableStateFlow(HomeUiState())
    val state: StateFlow<HomeUiState> = _state.asStateFlow()

    val continueWatching: StateFlow<List<HistoryEntry>> =
        container.library.continueWatching.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
    val favorites: StateFlow<List<FavoriteEntry>> =
        container.library.favorites.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    init {
        load(force = false)
    }

    fun load(force: Boolean) {
        _state.update { it.copy(loading = it.sections.isEmpty(), refreshing = force, error = null) }
        viewModelScope.launch {
            attempt { container.catalog.home(force) }
                .onSuccess { sections -> _state.update { HomeUiState(loading = false, sections = sections) } }
                .onFailure { e -> _state.update { it.copy(loading = false, refreshing = false, error = e.userMessage()) } }
        }
    }

    fun refreshLibrary() = container.library.invalidate()
}
