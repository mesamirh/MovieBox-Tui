package io.github.movieboxtui.android

import android.app.Application
import androidx.compose.material3.Text
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.navigation.DownloadsRoute
import io.github.movieboxtui.android.navigation.HomeRoute
import io.github.movieboxtui.android.navigation.LibraryRoute
import io.github.movieboxtui.android.navigation.LiveTvRoute
import io.github.movieboxtui.android.navigation.SearchRoute
import io.github.movieboxtui.android.navigation.navigateToTab
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import kotlin.reflect.KClass

/** Bottom-bar navigation with the app's real routes, on a real NavHost (Robolectric). */
@RunWith(AndroidJUnit4::class)
@Config(application = Application::class)
class TabNavigationTest {
    @get:Rule val compose = createComposeRule()
    private lateinit var nav: NavHostController

    private fun setUp() {
        compose.setContent {
            nav = rememberNavController()
            NavHost(nav, startDestination = HomeRoute) {
                composable<HomeRoute> { Text("home") }
                composable<SearchRoute> { Text("search") }
                composable<LiveTvRoute> { Text("live") }
                composable<LibraryRoute> { Text("library") }
                composable<DownloadsRoute> { Text("downloads") }
                composable<DetailsRoute> { Text("details") }
            }
        }
    }

    private fun go(block: NavHostController.() -> Unit) {
        compose.runOnIdle { nav.block() }
        compose.waitForIdle()
    }

    private fun assertAt(route: KClass<*>) = compose.runOnIdle {
        val current = nav.currentDestination
        assertEquals(route.simpleName, if (current?.hasRoute(route) == true) route.simpleName else current?.route)
    }

    private fun stack(): List<String> = compose.runOnIdle {
        nav.currentBackStack.value.mapNotNull { it.destination.route?.substringAfterLast('.')?.substringBefore('/') }
    }

    @Test
    fun homeTabReturnsHomeAfterHomesSearchShortcut() {
        setUp()
        go { navigateToTab(SearchRoute) } // Home's search icon
        assertAt(SearchRoute::class)
        go { navigateToTab(HomeRoute) } // bottom bar: Home
        assertAt(HomeRoute::class)
        assertEquals(listOf("HomeRoute"), stack().filter { it.endsWith("Route") })
    }

    @Test
    fun everyTabSitsDirectlyOnHomeAndHomeAlwaysWins() {
        setUp()
        for (tab in listOf(LiveTvRoute, SearchRoute, LibraryRoute, DownloadsRoute, SearchRoute)) {
            go { navigateToTab(tab) }
            assertEquals(2, stack().count { it.endsWith("Route") })
        }
        go { navigateToTab(HomeRoute) }
        assertAt(HomeRoute::class)
        go { navigateToTab(HomeRoute) } // re-selecting Home stays on Home
        assertAt(HomeRoute::class)
    }

    @Test
    fun backFromATabGoesHome() {
        setUp()
        go { navigateToTab(LibraryRoute) }
        go { popBackStack() }
        assertAt(HomeRoute::class)
    }

    @Test
    fun aTabKeepsItsOwnStackWhenYouComeBack() {
        setUp()
        go { navigateToTab(SearchRoute) }
        go { navigate(DetailsRoute("moviebox", "1", "Dune")) } // open a result
        go { navigateToTab(HomeRoute) }
        assertAt(HomeRoute::class)
        go { navigateToTab(SearchRoute) }
        assertAt(DetailsRoute::class) // the search tab comes back where it was left
        go { navigateToTab(HomeRoute) }
        assertAt(HomeRoute::class)
    }
}
