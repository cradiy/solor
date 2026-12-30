import java.util.Properties

plugins { id("com.android.application") version "9.2.1" }

val host = file(providers.gradleProperty("solorHost").get())
val video = providers.gradleProperty("solorVideo").map(String::toBoolean).get()
val libraries = file(providers.gradleProperty("solorLibraries").get())
val ndk = file(providers.gradleProperty("solorNdk").get())
val ndkProperties = Properties().apply {
    ndk.resolve("source.properties").inputStream().use { load(it) }
}

val alternateIcons = providers.gradleProperty("solorAlternateIcons")
    .map(String::toBoolean)
    .getOrElse(false)

android {
    namespace = "dev.solor.android"
    ndkPath = ndk.absolutePath
    ndkVersion = ndkProperties.getProperty("Pkg.Revision")
    compileSdk {
        version = release(providers.gradleProperty("solorSdkMajor").get().toInt()) {
            minorApiLevel = providers.gradleProperty("solorSdkMinor").get().toInt()
        }
    }
    defaultConfig {
        applicationId = providers.gradleProperty("solorApplicationId").get()
        versionName = providers.gradleProperty("solorVersionName").get()
        versionCode = providers.gradleProperty("solorVersionCode").get().toInt()
        minSdk = providers.gradleProperty("solorMinSdk").get().toInt()
        targetSdk = providers.gradleProperty("solorTargetSdk").get().toInt()
        manifestPlaceholders["solorAppName"] = providers.gradleProperty("solorAppName").get()
        manifestPlaceholders["solorActivity"] = providers.gradleProperty("solorActivity")
            .getOrElse("dev.solor.android.SolorActivity")
        ndk { abiFilters += providers.gradleProperty("solorAbis").get().split(",") }
    }
    sourceSets.getByName("main") {
        manifest.srcFile(
            host.resolve(
                if (alternateIcons) {
                    "src/main/AndroidManifestAlternateIcons.xml"
                } else {
                    "src/main/AndroidManifest.xml"
                },
            ),
        )
        kotlin.directories.add(host.resolve("src/main/kotlin").absolutePath)
        val playback = if (video) "video" else "audioOnly"
        kotlin.directories.add(host.resolve("src/$playback/kotlin").absolutePath)
        providers.gradleProperty("solorAppKotlin").orNull?.let {
            kotlin.directories.add(it)
        }
        for (property in listOf("solorAppResources", "solorIconResources")) {
            providers.gradleProperty(property).orNull?.let { res.directories.add(it) }
        }
        jniLibs.directories.add(libraries.absolutePath)
    }
    providers.gradleProperty("solorAppManifest").orNull?.let { overlay ->
        sourceSets.getByName("debug").manifest.srcFile(overlay)
        sourceSets.getByName("release").manifest.srcFile(overlay)
    }
}

dependencies {
    if (video) implementation("androidx.media3:media3-exoplayer:1.9.0")
}
