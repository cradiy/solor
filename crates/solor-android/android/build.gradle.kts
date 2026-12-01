import java.util.Properties

plugins { id("com.android.application") version "9.2.1" }

val host = file(providers.gradleProperty("solorHost").get())
val libraries = file(providers.gradleProperty("solorLibraries").get())
val ndk = file(providers.gradleProperty("solorNdk").get())
val ndkProperties = Properties().apply {
    ndk.resolve("source.properties").inputStream().use { load(it) }
}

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
        versionCode = 1
        minSdk = 26
        targetSdk = 36
        manifestPlaceholders["solorAppName"] = providers.gradleProperty("solorAppName").get()
        ndk { abiFilters += providers.gradleProperty("solorAbi").get() }
    }
    sourceSets.getByName("main") {
        manifest.srcFile(host.resolve("src/main/AndroidManifest.xml"))
        kotlin.directories.add(host.resolve("src/main/kotlin").absolutePath)
        jniLibs.directories.add(libraries.absolutePath)
    }
}
