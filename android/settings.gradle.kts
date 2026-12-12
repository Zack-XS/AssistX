pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        // Google Home APIs open-beta artifacts are installed here by Google's signed-in SDK download.
        mavenLocal()
        google()
        mavenCentral()
    }
}
rootProject.name = "Assistant"
include(":app")
