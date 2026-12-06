package io.github.movieboxtui.android.ui.home

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.LiveTv
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.ui.components.ErrorState
import io.github.movieboxtui.android.ui.components.Format
import io.github.movieboxtui.android.ui.components.PosterCard
import io.github.movieboxtui.android.ui.components.PosterRow
import io.github.movieboxtui.android.ui.components.SectionHeader
import io.github.movieboxtui.android.ui.components.SkeletonRow
import io.github.movieboxtui.android.ui.components.appViewModel
import io.github.movieboxtui.core.ffi.HomeSectionKind
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.providerKey
import kotlinx.coroutines.delay

fun MediaCard.detailsRoute() = DetailsRoute(providerKey(provider), id, title, posterUrl)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(onOpen: (DetailsRoute) -> Unit, onSearch: () -> Unit, onSettings: () -> Unit, onLiveTv: () -> Unit) {
    val vm = appViewModel { HomeViewModel(it) }
    val state by vm.state.collectAsState()
    val continueWatching by vm.continueWatching.collectAsState()
    val favorites by vm.favorites.collectAsState()
    val context = LocalContext.current
    LaunchedEffect(Unit) { vm.refreshLibrary() }

    Column(Modifier.fillMaxSize()) {
        TopAppBar(
            title = { Text("MovieBox-Tui", style = MaterialTheme.typography.titleLarge) },
            actions = {
                IconButton(onClick = onSearch) { Icon(Icons.Filled.Search, "Search") }
                IconButton(onClick = onSettings) { Icon(Icons.Filled.Settings, "Settings") }
            },
            colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
        )
        PullToRefreshBox(isRefreshing = state.refreshing, onRefresh = { vm.load(force = true) }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
                val featured = state.sections.firstOrNull { it.kind == HomeSectionKind.FEATURED }
                if (featured != null && featured.items.isNotEmpty()) {
                    item(key = "featured") { FeaturedCarousel(featured.items, onOpen) }
                }
                item(key = "quick") {
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        AssistChip(onClick = onLiveTv, label = { Text("Live TV") }, leadingIcon = { Icon(Icons.Filled.LiveTv, null, Modifier.size(18.dp)) })
                        AssistChip(onClick = onSearch, label = { Text("Search everything") }, leadingIcon = { Icon(Icons.Filled.Search, null, Modifier.size(18.dp)) })
                    }
                }
                if (continueWatching.isNotEmpty()) {
                    item(key = "continue") {
                        SectionHeader("Continue watching")
                        PosterRow(continueWatching, key = { "${it.providerKey}:${it.id}" }) { entry ->
                            PosterCard(
                                title = entry.title,
                                posterUrl = entry.posterUrl,
                                caption = if (entry.kind == MediaKind.SERIES) {
                                    Format.episode(entry.season.toInt(), entry.episode.toInt())
                                } else {
                                    entry.durationSecs?.let { "${Format.duration(it.toLong() - entry.positionSecs.toLong())} left" }
                                },
                                progress = entry.progressPercent?.div(100f),
                                onClick = {
                                    context.startActivity(
                                        PlaybackRequest(
                                            kind = PlaybackRequest.Kind.TITLE,
                                            title = entry.title,
                                            provider = entry.providerKey,
                                            id = entry.id,
                                            series = entry.kind == MediaKind.SERIES,
                                            year = entry.year,
                                            posterUrl = entry.posterUrl,
                                            season = entry.season.toInt(),
                                            episode = entry.episode.toInt(),
                                        ).toIntent(context),
                                    )
                                },
                            )
                        }
                    }
                }
                if (favorites.isNotEmpty()) {
                    item(key = "favorites") {
                        SectionHeader("Your favorites")
                        PosterRow(favorites, key = { "${it.providerKey}:${it.id}" }) { fav ->
                            PosterCard(fav.title, fav.posterUrl, caption = fav.year) {
                                onOpen(DetailsRoute(fav.providerKey, fav.id, fav.title, fav.posterUrl))
                            }
                        }
                    }
                }
                when {
                    state.loading -> items(4) { SkeletonRow() }
                    state.error != null && state.sections.isEmpty() -> item {
                        ErrorState(state.error!!, onRetry = { vm.load(force = true) })
                    }
                }
                state.sections.filter { it.kind != HomeSectionKind.FEATURED }.forEachIndexed { index, section ->
                    item(key = "section-$index-${section.title}") {
                        SectionHeader(
                            section.title,
                            subtitle = section.groupTitle ?: if (section.kind == HomeSectionKind.UPCOMING) "Coming soon" else null,
                        )
                        PosterRow(section.items, key = { "${it.provider}:${it.id}" }) { card ->
                            PosterCard(card.title, card.posterUrl, caption = card.year, rating = card.rating) { onOpen(card.detailsRoute()) }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun FeaturedCarousel(items: List<MediaCard>, onOpen: (DetailsRoute) -> Unit) {
    val pager = rememberPagerState { items.size }
    LaunchedEffect(pager, items.size) {
        while (items.size > 1) {
            delay(7_000)
            pager.animateScrollToPage((pager.currentPage + 1) % items.size)
        }
    }
    Column {
        HorizontalPager(state = pager, contentPadding = PaddingValues(horizontal = 16.dp), pageSpacing = 12.dp) { page ->
            val card = items[page]
            Box(
                Modifier
                    .fillMaxWidth()
                    .aspectRatio(16f / 9f)
                    .clip(RoundedCornerShape(16.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .clickable { onOpen(card.detailsRoute()) },
            ) {
                AsyncImage(
                    model = card.backdropUrl ?: card.posterUrl,
                    contentDescription = card.title,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize(),
                )
                Box(
                    Modifier.fillMaxSize().background(
                        Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.85f)), startY = 120f),
                    ),
                )
                Column(Modifier.align(Alignment.BottomStart).padding(16.dp)) {
                    Text(card.title, style = MaterialTheme.typography.headlineSmall, color = Color.White, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    card.genre?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = Color.White.copy(alpha = 0.8f), maxLines = 1) }
                    Spacer(Modifier.height(8.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { onOpen(card.detailsRoute()) }) {
                            Icon(Icons.Filled.PlayArrow, null)
                            Text("Watch")
                        }
                        FilledTonalButton(onClick = { onOpen(card.detailsRoute()) }) {
                            Icon(Icons.Filled.Info, null)
                            Text(" Details")
                        }
                    }
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.Center) {
            repeat(items.size.coerceAtMost(12)) { i ->
                Box(
                    Modifier
                        .padding(3.dp)
                        .size(if (i == pager.currentPage) 8.dp else 6.dp)
                        .clip(CircleShape)
                        .background(if (i == pager.currentPage) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline),
                )
            }
        }
    }
}
