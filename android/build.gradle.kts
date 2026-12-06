// Root build: plugin versions are declared once here (apply false) and resolved from
// gradle/libs.versions.toml. Declaring the Kotlin plugin pins the Kotlin Gradle Plugin
// version used by AGP's built-in Kotlin support.
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.kotlin.android) apply false
    alias(libs.plugins.kotlin.compose) apply false
    alias(libs.plugins.kotlin.serialization) apply false
    alias(libs.plugins.ksp) apply false
    alias(libs.plugins.room) apply false
}

// Robolectric test JVMs: bounded heap, one fork at a time (keeps 8 GB machines out of OOM).
subprojects {
    tasks.withType<Test>().configureEach {
        maxHeapSize = "1g"
        maxParallelForks = 1
    }
}
