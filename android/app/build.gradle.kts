import java.util.Properties

plugins {
    id("com.android.application")
}

// The versions are written down once, in the Rust sources.
val root = rootProject.projectDir.parentFile
val mystify = Regex("(?m)^version = \"([0-9.]+)\"").find(root.resolve("Cargo.toml").readText())!!.groupValues[1]
val living = Regex("living-lyrics/([0-9.]+)").find(root.resolve("crates/mystify/src/adapted.rs").readText())!!.groupValues[1]
fun number(version: String) = version.split(".").map(String::toInt).let { (a, b, c) -> a * 10000 + b * 100 + c }

// Whoever builds it signs with a key of their own. Updates only install over the same key.
val key = Properties().apply {
    val file = File(System.getenv("MYSTIFY_KEY") ?: "${System.getProperty("user.home")}/.android/mystify/key.properties")
    if (file.isFile) file.inputStream().use(::load)
}

android {
    namespace = "vip.nyxz.mystify"
    compileSdk = 36

    defaultConfig {
        applicationId = "vip.nyxz.mystify"
        minSdk = 29
        targetSdk = 36
        // Both versions count, so that either can be new.
        versionCode = number(mystify) * 1000 + number(living) / 100 % 1000
        versionName = "$mystify+$living"
        ndk { abiFilters += listOf("arm64-v8a") }
    }

    signingConfigs {
        if (key.isNotEmpty()) create("own") {
            storeFile = File(key.getProperty("file"))
            storePassword = key.getProperty("password")
            keyAlias = key.getProperty("alias")
            keyPassword = key.getProperty("password")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName(if (key.isNotEmpty()) "own" else "debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
