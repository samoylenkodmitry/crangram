// CranGram's Android build, driven by the Cranpose Gradle plugin.
plugins {
    id("com.android.application")
    id("dev.cranpose.android")
}

fun cargoWorkspaceVersion(): String {
    val cargoToml = file("../../../Cargo.toml").readText()
    val match = Regex("""(?m)^\s*version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"""").find(cargoToml)
    return match?.groupValues?.get(1) ?: "0.1.0"
}

fun releaseVersionName(): String {
    val envVer = System.getenv("CRANGRAM_VERSION")?.removePrefix("v")?.takeIf { it.isNotBlank() }
    val tag = System.getenv("GITHUB_REF_NAME")?.removePrefix("v")?.takeIf { it.isNotBlank() && it.matches(Regex("""[0-9]+\.[0-9]+\.[0-9]+""")) }
    return envVer ?: tag ?: cargoWorkspaceVersion()
}

fun releaseVersionCode(): Int {
    val version = releaseVersionName()
    val parts = version.split(".").mapNotNull { it.toIntOrNull() }
    if (parts.size != 3) {
        throw GradleException("version name '$version' is not MAJOR.MINOR.PATCH")
    }
    val (major, minor, patch) = parts
    return major * 1_000_000 + minor * 10_000 + patch
}

val releaseKeystorePath: String? = System.getenv("CRANGRAM_RELEASE_KEYSTORE")

fun requiredSigningEnv(name: String): String =
    System.getenv(name)
        ?: throw GradleException("$name must be set when CRANGRAM_RELEASE_KEYSTORE is configured")

val isCiBuild = (System.getenv("CI") ?: "").isNotEmpty() ||
    (System.getenv("GITHUB_ACTIONS") ?: "").isNotEmpty()
val splitAbis = isCiBuild || providers.gradleProperty("crangramSplitAbis").orNull == "true"

val configuredReleaseAbis: List<String> = providers.gradleProperty("cranposeReleaseAbis")
    .orNull
    ?.split(",")
    ?.map { it.trim() }
    ?.filter { it.isNotEmpty() }
    ?: listOf("arm64-v8a", "armeabi-v7a", "x86", "x86_64")

val bundledEnv = buildMap {
    System.getenv("CRANGRAM_API_ID")?.takeIf { it.isNotBlank() }?.let { put("CRANGRAM_API_ID", it) }
    System.getenv("CRANGRAM_API_HASH")?.takeIf { it.isNotBlank() }?.let { put("CRANGRAM_API_HASH", it) }
}

cranpose {
    workspaceRoot.set("../../..")
    cargoPackage.set("crangram-app")
    features.set(listOf("android"))
    debugAbis.set(listOf("arm64-v8a"))
    releaseAbis.set(configuredReleaseAbis)
    environment.set(bundledEnv)
    label.set("CranGram")
    theme.set("@style/CranGramActivity")
    // The link to CranGram on a paired Wear OS watch
    services.add("wearable")
}

android {
    namespace = "dev.cranpose.crangram"
    compileSdk = 37

    defaultConfig {
        applicationId = "dev.cranpose.crangram"
        minSdk = 26
        targetSdk = 36
        versionCode = releaseVersionCode()
        versionName = releaseVersionName()
    }

    signingConfigs {
        if (releaseKeystorePath != null) {
            create("release") {
                storeFile = file(releaseKeystorePath)
                storePassword = requiredSigningEnv("CRANGRAM_RELEASE_KEYSTORE_PASSWORD")
                keyAlias = requiredSigningEnv("CRANGRAM_RELEASE_KEY_ALIAS")
                keyPassword = requiredSigningEnv("CRANGRAM_RELEASE_KEY_PASSWORD")
            }
        }
    }

    splits {
        abi {
            isEnable = splitAbis
            isUniversalApk = false
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
        }
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = if (releaseKeystorePath != null) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
    }
}
