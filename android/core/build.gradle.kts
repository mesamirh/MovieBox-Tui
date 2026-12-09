import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import javax.inject.Inject

plugins {
    alias(libs.plugins.android.library)
}

/**
 * Builds the Rust adapter crate (`android/rust/moviebox-android`) for the requested Android
 * ABIs with cargo-ndk and stages the shared libraries as generated jniLibs.
 */
abstract class CargoNdkBuild : DefaultTask() {
    @get:Inject abstract val execOps: ExecOperations
    @get:Input abstract val cargo: Property<String>
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val profile: Property<String>
    @get:Input abstract val platform: Property<Int>
    @get:Input abstract val ndkHome: Property<String>
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:Internal abstract val workspaceDir: DirectoryProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun build() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
        val args = mutableListOf(cargo.get(), "ndk", "--platform", platform.get().toString())
        abis.get().forEach { args += listOf("-t", it) }
        args += listOf("-o", out.absolutePath, "build", "--locked", "--profile", profile.get(), "-p", "moviebox-android")
        execOps.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(args)
            environment("ANDROID_NDK_HOME", ndkHome.get())
        }
    }
}

/** Builds the adapter for the host so JVM unit tests can load the real library via JNA. */
abstract class CargoHostBuild : DefaultTask() {
    @get:Inject abstract val execOps: ExecOperations
    @get:Input abstract val cargo: Property<String>
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:Internal abstract val workspaceDir: DirectoryProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun build() {
        val targetDir = workspaceDir.get().asFile.resolve("target")
        execOps.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(cargo.get(), "build", "--locked", "--profile", "android-dev", "-p", "moviebox-android")
        }
        val built = targetDir.resolve("android-dev").listFiles { f -> f.name.startsWith("libmoviebox_android.") && !f.name.endsWith(".d") && !f.name.endsWith(".rlib") }
            ?: emptyArray()
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
        built.forEach { it.copyTo(out.resolve(it.name), overwrite = true) }
    }
}

/** Generates the Kotlin bindings from the compiled library (UniFFI library mode). */
abstract class UniffiBindgen : DefaultTask() {
    @get:Inject abstract val execOps: ExecOperations
    @get:Input abstract val cargo: Property<String>
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val nativeLibs: DirectoryProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE) abstract val uniffiConfig: RegularFileProperty
    @get:Internal abstract val workspaceDir: DirectoryProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun generate() {
        val library = nativeLibs.get().asFile.walkTopDown()
            .first { it.isFile && it.name.startsWith("libmoviebox_android.") }
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
        execOps.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(
                cargo.get(), "run", "-q", "--locked", "-p", "uniffi-bindgen", "--",
                "generate", "--library", library.absolutePath,
                "--language", "kotlin", "--out-dir", out.absolutePath, "--no-format",
            )
        }
    }
}

val ndkVersionPinned = "29.0.14206865"
val minSdkVersion = 26

android {
    namespace = "io.github.movieboxtui.core"
    compileSdk = 37
    compileSdkMinor = 2
    ndkVersion = ndkVersionPinned

    defaultConfig {
        minSdk = minSdkVersion
        consumerProguardFiles("consumer-rules.pro")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

val rustWorkspace = rootProject.layout.projectDirectory.dir("rust")
val repoRoot = rootProject.layout.projectDirectory.dir("..")
val cargoExecutable = providers.gradleProperty("moviebox.cargo")
    .orElse(providers.environmentVariable("CARGO"))
    .orElse(providers.environmentVariable("HOME").map { home ->
        val candidate = File(home, ".cargo/bin/cargo")
        if (candidate.exists()) candidate.absolutePath else "cargo"
    })
    .orElse("cargo")
val rustSources = files(
    rustWorkspace.dir("moviebox-android/src"),
    rustWorkspace.file("moviebox-android/Cargo.toml"),
    rustWorkspace.file("moviebox-android/build.rs"),
    rustWorkspace.file("Cargo.toml"),
    rustWorkspace.file("Cargo.lock"),
    repoRoot.dir("src"),
    repoRoot.file("Cargo.toml"),
    rootProject.layout.projectDirectory.file("upstream-version.json"),
)

val cargoBuildNativeCore = tasks.register<CargoNdkBuild>("cargoBuildNativeCore") {
    group = "rust"
    description = "Builds libmoviebox_android.so for the configured ABIs with cargo-ndk."
    cargo.set(cargoExecutable)
    abis.set(providers.gradleProperty("moviebox.abis").orElse("arm64-v8a").map { it.split(',').map(String::trim).filter(String::isNotEmpty) })
    profile.set(providers.gradleProperty("moviebox.rustProfile").orElse("android-dev"))
    platform.set(minSdkVersion)
    ndkHome.set(androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/$ndkVersionPinned").asFile.absolutePath })
    sources.from(rustSources)
    workspaceDir.set(rustWorkspace)
    outputDir.set(layout.buildDirectory.dir("generated/rust/jniLibs"))
}

val cargoBuildHostCore = tasks.register<CargoHostBuild>("cargoBuildHostCore") {
    group = "rust"
    description = "Builds the native core for the host (JVM unit tests)."
    cargo.set(cargoExecutable)
    sources.from(rustSources)
    workspaceDir.set(rustWorkspace)
    outputDir.set(layout.buildDirectory.dir("generated/rust/host"))
}

val generateUniffiBindings = tasks.register<UniffiBindgen>("generateUniffiBindings") {
    group = "rust"
    description = "Generates Kotlin bindings for the native core with uniffi-bindgen."
    cargo.set(cargoExecutable)
    nativeLibs.set(cargoBuildNativeCore.flatMap { it.outputDir })
    uniffiConfig.set(rustWorkspace.file("moviebox-android/uniffi.toml"))
    workspaceDir.set(rustWorkspace)
    outputDir.set(layout.buildDirectory.dir("generated/uniffi/kotlin"))
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoBuildNativeCore, CargoNdkBuild::outputDir)
        variant.sources.kotlin?.addGeneratedSourceDirectory(generateUniffiBindings, UniffiBindgen::outputDir)
    }
}

tasks.withType<Test>().configureEach {
    dependsOn(cargoBuildHostCore)
    val hostLibDir = cargoBuildHostCore.flatMap { it.outputDir }.map { it.asFile.absolutePath }
    jvmArgumentProviders.add(CommandLineArgumentProvider { listOf("-Djna.library.path=${hostLibDir.get()}") })
    // Tests that contact real providers run only with -Pmoviebox.liveTests=true (they are reported as skipped otherwise).
    val liveTests = providers.gradleProperty("moviebox.liveTests").orElse("false")
    inputs.property("moviebox.liveTests", liveTests)
    systemProperty("moviebox.liveTests", liveTests.get())
}

dependencies {
    api(libs.kotlinx.coroutines.android)
    implementation(libs.androidx.annotation)
    implementation("net.java.dev.jna:jna:${libs.versions.jna.get()}@aar")

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.jna.jvm)
}
