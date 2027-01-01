// OxIDE Companion for Android (ADR 0026). Its first step is `cargo xtask
// android-core`, which writes the Rust core, its Kotlin bindings, and the
// desktop's colors, icons and font to `apps/android/Generated/`.
//
// No signing setting is kept in the repository, as for iOS (D-1797406901):
// `assembleRelease` makes an unsigned APK.

import javax.xml.parsers.DocumentBuilderFactory
import org.gradle.api.artifacts.component.ModuleComponentIdentifier
import org.gradle.maven.MavenModule
import org.gradle.maven.MavenPomArtifact
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

val repository = rootDir.resolve("../..").canonicalFile
val generated = rootDir.resolve("Generated")

android {
    namespace = "com.childishforces.oxide.companion"
    compileSdk { version = release(37) { minorApiLevel = 2 } }

    defaultConfig {
        // The maintainer's choice; it can't change once it's published.
        applicationId = "com.childishforces.oxide.companion"
        // `MIN_SDK` in xtask/src/android.rs too.
        minSdk = 31
        targetSdk = 37
        // Those the core is built for (`TARGETS` in xtask/src/android.rs).
        // Libraries bring code for others, where the app would install and
        // then not start.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        // A development build's; a release's are given to Gradle
        // (`-PappVersion=0.3.0 -PappBuild=12`).
        versionName = providers.gradleProperty("appVersion").getOrElse("0.1.0")
        versionCode = providers.gradleProperty("appBuild").getOrElse("1").toInt()
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    sourceSets["main"].apply {
        kotlin.directories += generated.resolve("kotlin").path
        res.directories += generated.resolve("res").path
    }
    for (type in listOf("debug", "release")) {
        sourceSets[type].jniLibs.directories += generated.resolve("jniLibs/$type").path
    }
    packaging {
        resources.excludes += "META-INF/{AL2.0,LGPL2.1}"
    }
    lint {
        // The generated bindings aren't ours to fix.
        ignoreWarnings = false
        checkDependencies = false
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

dependencies {
    implementation(libs.activity.compose)
    implementation(libs.core.ktx)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.navigation3.ui)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.media3.exoplayer)
    implementation(libs.coroutines.android)
    implementation(libs.jna) { artifact { type = "aar" } }
    implementation(libs.zxing.core)
    implementation(libs.commonmark)
    implementation(libs.commonmark.strikethrough)
    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
}

// MARK: The Rust core

/** Builds the core for one build type; cargo decides what's out of date. */
fun coreTask(name: String, release: Boolean) =
    tasks.register<Exec>(name) {
        description = "Builds the Rust core, its bindings and the desktop's resources"
        workingDir = repository
        // Gradle run from an IDE may not have cargo on its PATH.
        val cargo = File(System.getProperty("user.home"), ".cargo/bin/cargo")
        val abis = providers.gradleProperty("abi").orNull?.split(',').orEmpty()
        commandLine(
            buildList {
                add(if (cargo.exists()) cargo.path else "cargo")
                addAll(listOf("xtask", "android-core"))
                abis.forEach { addAll(listOf("--abi", it)) }
                if (release) add("--release")
            }
        )
        environment("ANDROID_HOME", androidComponents.sdkComponents.sdkDirectory.get().asFile.path)
    }

val coreDebug = coreTask("coreDebug", release = false)
val coreRelease = coreTask("coreRelease", release = true)

// Both write the bindings and resources, which are the same: one at a time.
coreRelease.configure { mustRunAfter(coreDebug) }
tasks.configureEach {
    if (name == "preDebugBuild") dependsOn(coreDebug)
    if (name == "preReleaseBuild") dependsOn(coreRelease)
}

// MARK: Third-party notices

/**
 * Writes `THIRD-PARTY-NOTICES.txt` into the app: the Rust core's, then each
 * library's in the release's class path, by the license its POM names. A
 * license not in `licenses/` fails the build, so a new library's is looked at
 * first (D-1102).
 */
abstract class NoticesTask : DefaultTask() {
    /** `group:name:version` and its licenses' names, tab-separated. */
    @get:Input abstract val libraries: ListProperty<String>
    @get:InputFile abstract val core: RegularFileProperty
    @get:InputDirectory abstract val texts: DirectoryProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction
    fun write() {
        val known = mapOf(
            "apache" to "Apache-2.0.txt",
            "bsd-2-clause" to "BSD-2-Clause-commonmark.txt",
            "bsd 2-clause" to "BSD-2-Clause-commonmark.txt",
            "mit license" to "MIT-checker-qual.txt",
        )
        val used = sortedSetOf<String>()
        val rule = "=".repeat(78)
        val list = libraries.get().sorted().joinToString("\n") { line ->
            val (id, licenses) = line.split('\t')
            val file = known.entries.firstOrNull { (word, _) -> licenses.lowercase().contains(word) }?.value
                ?: throw GradleException("$id is under \"$licenses\": add its text to licenses/ (CLAUDE.md, licensing)")
            if (file.startsWith("BSD") && !id.startsWith("org.commonmark:")) {
                throw GradleException("$id has a BSD license of its own: add its text to licenses/")
            }
            if (file.startsWith("MIT") && !id.startsWith("org.checkerframework:")) {
                throw GradleException("$id has an MIT license of its own: add its text to licenses/")
            }
            used += file
            "$id  [$file]"
        } + "\nMaterial Symbols, as the icons in the app  [Apache-2.0.txt]"
        val texts = used.joinToString("\n") { "\n$rule\n$it\n$rule\n\n${texts.file(it).get().asFile.readText()}" }
        out.get().asFile.mkdirs()
        out.file("THIRD-PARTY-NOTICES.txt").get().asFile.writeText(
            core.get().asFile.readText() + "\n$rule\nAndroid libraries in the app\n$rule\n\n$list\n$texts"
        )
    }
}

fun licenseOf(id: ModuleComponentIdentifier): String {
    // A POM without a license takes its parent's.
    var at = Triple(id.group, id.module, id.version)
    repeat(4) {
        val pom = dependencies.createArtifactResolutionQuery()
            .forModule(at.first, at.second, at.third)
            .withArtifacts(MavenModule::class.java, MavenPomArtifact::class.java)
            .execute().resolvedComponents
            .flatMap { it.getArtifacts(MavenPomArtifact::class.java) }
            .filterIsInstance<org.gradle.api.artifacts.result.ResolvedArtifactResult>()
            .firstOrNull()?.file ?: return ""
        val root = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(pom).documentElement
        val names = root.getElementsByTagName("license")
        if (names.length > 0) {
            return (0 until names.length).joinToString(", ") {
                val license = names.item(it) as org.w3c.dom.Element
                license.getElementsByTagName("name").item(0)?.textContent.orEmpty().trim()
            }
        }
        val parent = root.getElementsByTagName("parent").item(0) as? org.w3c.dom.Element ?: return ""
        fun of(tag: String) = parent.getElementsByTagName(tag).item(0).textContent.trim()
        at = Triple(of("groupId"), of("artifactId"), of("version"))
    }
    return ""
}

androidComponents {
    onVariants { variant ->
        val notices = tasks.register<NoticesTask>("${variant.name}Notices") {
            dependsOn(if (variant.buildType == "release") coreRelease else coreDebug)
            core = generated.resolve("assets/THIRD-PARTY-NOTICES.txt")
            texts = rootDir.resolve("licenses")
            val resolved = variant.runtimeConfiguration.incoming.resolutionResult.rootComponent
            libraries = resolved.map { top ->
                val seen = linkedSetOf<ModuleComponentIdentifier>()
                val left = ArrayDeque(listOf(top))
                val visited = mutableSetOf(top.id)
                while (left.isNotEmpty()) {
                    val c = left.removeFirst()
                    (c.id as? ModuleComponentIdentifier)?.let { seen += it }
                    c.dependencies.filterIsInstance<org.gradle.api.artifacts.result.ResolvedDependencyResult>()
                        .forEach { if (visited.add(it.selected.id)) left += it.selected }
                }
                // Platforms only choose versions: nothing of them ships.
                seen.filter { !it.module.endsWith("-bom") }.map { "${it.group}:${it.module}:${it.version}\t${licenseOf(it)}" }
            }
        }
        variant.sources.assets?.addGeneratedSourceDirectory(notices, NoticesTask::out)
    }
}
