plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

// The Rust core for Android. The build of `rove-ffi` writes here, and nothing in it is committed:
//   kotlin/                     the UniFFI Kotlin bindings
//   jniLibs/<abi>/librove_ffi.so
// Another place can be given with -Prove.ffi.dir=<path>. Without the directory the app builds as an empty shell.
val roveFfi: File = rootProject.file(
    providers.gradleProperty("rove.ffi.dir").getOrElse("../../target/uniffi/android"),
)
val hasRoveFfi = roveFfi.resolve("kotlin").isDirectory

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
    compileSdk = 37

    defaultConfig {
        // Not final: an application id cannot change after the first store release.
        applicationId = "app.rove"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = roveVersion
    }

    buildFeatures {
        buildConfig = true
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets.named("main") {
        kotlin.directories.add(roveFfi.resolve("kotlin").path)
        jniLibs.directories.add(roveFfi.resolve("jniLibs").path)
    }

    lint {
        warningsAsErrors = true
        // New library versions must not break an unchanged build.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    debugImplementation(libs.compose.ui.tooling)
    implementation(libs.activity.compose)

    if (hasRoveFfi) {
        implementation(variantOf(libs.jna) { artifactType("aar") })
        implementation(libs.coroutines.android)
    }
}
