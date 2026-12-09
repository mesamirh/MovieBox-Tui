package io.github.movieboxtui.android.navigation

import androidx.navigation.NavController
import androidx.navigation.NavGraph.Companion.findStartDestination

/**
 * Switches to a bottom-bar tab. Every tab sits directly on top of Home and keeps its own saved
 * state (scroll position, search results).
 *
 * Use this for every navigation to a tab — the bottom bar and shortcuts such as Home's search
 * icon alike. Pushing a tab with a plain `navigate()` puts it on Home's own back stack; Home's
 * saved state then contains that tab, and tapping Home restores it instead of showing Home.
 */
fun NavController.navigateToTab(route: Any) {
    navigate(route) {
        popUpTo(graph.findStartDestination().id) { saveState = true }
        launchSingleTop = true
        restoreState = true
    }
}
