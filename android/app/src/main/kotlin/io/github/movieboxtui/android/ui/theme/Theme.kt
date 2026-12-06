package io.github.movieboxtui.android.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import io.github.movieboxtui.data.settings.ThemeMode

val Accent = Color(0xFF5C7CFA)
val Gold = Color(0xFFFFC857)

private val Cinema = darkColorScheme(
    primary = Accent,
    onPrimary = Color.White,
    primaryContainer = Color(0xFF26346B),
    onPrimaryContainer = Color(0xFFDDE3FF),
    secondary = Gold,
    onSecondary = Color(0xFF241A00),
    tertiary = Color(0xFF63E6BE),
    background = Color(0xFF0B0D12),
    onBackground = Color(0xFFE7E9EF),
    surface = Color(0xFF12151C),
    onSurface = Color(0xFFE7E9EF),
    surfaceVariant = Color(0xFF1C2130),
    onSurfaceVariant = Color(0xFFA9B0C2),
    surfaceContainer = Color(0xFF161A23),
    surfaceContainerHigh = Color(0xFF1C2130),
    surfaceContainerHighest = Color(0xFF242A3A),
    outline = Color(0xFF3A4152),
    error = Color(0xFFFF6B6B),
)

private val Amoled = Cinema.copy(
    background = Color.Black,
    surface = Color(0xFF06070A),
    surfaceContainer = Color(0xFF0B0D12),
)

private val Daylight = lightColorScheme(primary = Color(0xFF3B5BDB), secondary = Color(0xFFB7791F))

private val AppTypography = Typography().let { base ->
    base.copy(
        headlineSmall = base.headlineSmall.copy(fontWeight = FontWeight.Bold),
        titleLarge = base.titleLarge.copy(fontWeight = FontWeight.Bold),
        titleMedium = base.titleMedium.copy(fontWeight = FontWeight.SemiBold),
        labelSmall = TextStyle(fontSize = 11.sp, fontWeight = FontWeight.Medium, letterSpacing = 0.3.sp),
    )
}

@Composable
fun MovieBoxTheme(mode: ThemeMode = ThemeMode.DARK, content: @Composable () -> Unit) {
    val scheme = when (mode) {
        ThemeMode.DARK -> Cinema
        ThemeMode.AMOLED -> Amoled
        ThemeMode.SYSTEM -> if (isSystemInDarkTheme()) Cinema else Daylight
    }
    MaterialTheme(colorScheme = scheme, typography = AppTypography, content = content)
}
