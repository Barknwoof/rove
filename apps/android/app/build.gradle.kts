plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

// One version for every client: the Cargo workspace.
val roveVersion: String = providers
    .fileContents(rootProject.layout.projectDirectory.file("../../Cargo.toml"))
    .asText
    .map { text ->
        Regex("""\[workspace\.package]\s*version = "([^"]+)"""").find(text)?.groupValues?.get(1)
            ?: error("Cargo.toml has no version in [workspace.package]")
    }
    .get()

android {
    namespace = "app.rove"
    // Compose 1.13 needs the 37.1 minor release.
    compileSdk {
        version = release(37) {
            minorApiLevel = 1
        }
    }

    defaultConfig {
        // Not final: an application id cannot change after the first store release.
        applicationId = "app.rove"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = roveVersion
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildFeatures {
        buildConfig = true
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        warningsAsErrors = true
        // New library versions must not break an unchanged build.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
    }
}

dependencies {
    implementation(project(":platform"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    debugImplementation(libs.compose.ui.tooling)
    implementation(libs.activity.compose)

    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
}
