package io.github.movieboxtui.android.navigation

import kotlinx.serialization.Serializable

@Serializable object HomeRoute
@Serializable object SearchRoute
@Serializable object LiveTvRoute
@Serializable object LibraryRoute
@Serializable object DownloadsRoute
@Serializable object SettingsRoute
@Serializable object NetworkSettingsRoute
@Serializable object FtpServersRoute
@Serializable object AboutRoute

@Serializable
data class DetailsRoute(val provider: String, val id: String, val title: String, val poster: String? = null)

@Serializable
data class FtpEditRoute(val serverId: Long = -1L)

@Serializable
data class FtpBrowseRoute(val serverId: Long, val path: String = "")
