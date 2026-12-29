// Everything between Android and the Rust core: the UniFFI bindings with their native library, opening the core and
// the secret store. The app and, later, the playback service use the core through this module.
plugins {
    alias(libs.plugins.android.library)
}

// `tools/android/build-core.sh` writes the core here, and nothing in it is committed:
//   kotlin/                     the UniFFI Kotlin bindings
//   jniLibs/<abi>/librove_ffi.so
// Another place can be given with -Prove.ffi.dir=<path>.
val roveFfi: File = rootProject.file(
    providers.gradleProperty("rove.ffi.dir").getOrElse("../../target/uniffi/android"),
)

android {
    namespace = "app.rove.platform"
    // Compose 1.13 needs the 37.1 minor release.
    compileSdk {
        version = release(37) {
            minorApiLevel = 1
        }
    }

    defaultConfig {
        minSdk = 26
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // A directory with a seeded library, for the measurements of spike S1. Without it they are skipped.
    providers.gradleProperty("rove.bench.dir").orNull?.let { seeded ->
        sourceSets.named("androidTest") { assets.directories.add(rootProject.file(seeded).path) }
    }

    lint {
        warningsAsErrors = true
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
    }
}

/** Copies a part of the core into the build, so that Android's tools treat it as generated and lint leaves it alone. */
abstract class TakeCore : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val part: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @get:Inject
    abstract val files: FileSystemOperations

    @TaskAction
    fun take() {
        files.sync {
            from(part)
            into(output)
        }
    }
}

fun takeCore(name: String, folder: String) = tasks.register<TakeCore>(name) {
    description = "Needs tools/android/build-core.sh to have run."
    part = roveFfi.resolve(folder)
}

val takeBindings = takeCore("takeCoreBindings", "kotlin")
val takeLibraries = takeCore("takeCoreLibraries", "jniLibs")

androidComponents {
    onVariants { variant ->
        variant.sources.kotlin?.addGeneratedSourceDirectory(takeBindings, TakeCore::output)
        variant.sources.jniLibs?.addGeneratedSourceDirectory(takeLibraries, TakeCore::output)
    }
}

dependencies {
    // The bindings load the core through JNA and are in the signatures that the app sees.
    api(variantOf(libs.jna) { artifactType("aar") })
    api(libs.coroutines.android)

    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
}
