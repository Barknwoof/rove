// Kotlin itself is built into the Android Gradle plugin since 9.0. The Compose plugin sets its version.
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.compose.compiler) apply false
}
