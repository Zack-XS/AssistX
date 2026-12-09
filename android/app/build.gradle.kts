plugins {
    id("com.android.application")
}

val googleHomeSdkRequested = providers.gradleProperty("googleHomeSdk").orNull == "true"
val googleHomeSdkPresent = run {
    val repo = file(System.getProperty("user.home") + "/.m2/repository/com/google/android/gms")
    file("$repo/play-services-home/17.12.0").isDirectory && file("$repo/play-services-home-types/17.12.0").isDirectory
}
if (googleHomeSdkRequested && !googleHomeSdkPresent) {
    throw GradleException("Google Home SDK 17.12.0 is not in Maven Local. See docs/plugins/google-home.md.")
}
val googleHomeSdkEnabled = googleHomeSdkRequested || googleHomeSdkPresent

android {
    namespace = "app.assistant"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.assistant"
        minSdk = 31
        targetSdk = 36
        // Each build counts up, so a new APK installs over the old one.
        val build = (System.getenv("APP_VERSION_CODE") ?: "1").toInt()
        versionCode = build
        versionName = "0.1.$build"
        // Where the app connects first. Change it in the app or build with -PserverUrl=...
        val server = providers.gradleProperty("serverUrl").orElse("http://localhost:8790").get()
        buildConfigField("String", "DEFAULT_SERVER", "\"$server\"")
    }

    // A key of our own, kept on the build server, so each new build installs over the last one.
    signingConfigs {
        create("release") {
            storeFile = file(System.getenv("APP_KEYSTORE") ?: "release.keystore")
            storePassword = System.getenv("APP_KEYSTORE_PASS") ?: ""
            keyAlias = "assistant"
            keyPassword = System.getenv("APP_KEYSTORE_PASS") ?: ""
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("release")
        }
    }

    buildFeatures { buildConfig = true }

    if (googleHomeSdkEnabled) {
        sourceSets.getByName("main").java.srcDir("src/googleHome/java")
    }

    // Pinned. Health Connect reads body numbers on the phone; coroutines run its suspend calls.
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation("androidx.health.connect:connect-client:1.1.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // Reads text in photos on the phone; the model is bundled in the app (no Google services, no network).
    implementation("com.google.mlkit:text-recognition:16.0.1")
    // FileProvider: hands the camera app a file to save the photo in.
    implementation("androidx.core:core:1.13.1")
    // Activity result registration is required by the optional Google Home connector.
    implementation("androidx.activity:activity:1.10.1")
    if (googleHomeSdkEnabled) {
        // Open-beta Home APIs are downloaded to Maven Local from Google Home Developers.
        implementation("com.google.android.gms:play-services-home:17.12.0")
        implementation("com.google.android.gms:play-services-home-types:17.12.0")
        implementation("com.google.android.gms:play-services-auth:21.6.0")
    }
    // Local unit tests: the pure Safety checks (URL, chat id, text cap) need no phone.
    testImplementation("junit:junit:4.13.2")
}

// The screens are the web page in ../server/examples/dummy-client/index.html.
// Building copies the latest page in.
val copyWeb = tasks.register<Copy>("copyWeb") {
    val src = rootProject.file("../server/examples/dummy-client/index.html")
    onlyIf { src.exists() }
    from(src)
    into(layout.projectDirectory.dir("src/main/assets"))
}
tasks.named("preBuild") { dependsOn(copyWeb) }
