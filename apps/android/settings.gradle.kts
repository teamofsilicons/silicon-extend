pluginManagement {
    repositories {
        // Every plugin comes from these two. Gradle's own portal has other copies of the same files, so with
        // it a short outage of Maven Central looks like a file somebody changed.
        google()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        maven { url = uri("https://jitpack.io"); content { includeGroupByRegex("com\\.github\\.MuntashirAkon.*") } }
    }
}

rootProject.name = "silicon-extend-android"
include(":app")
include(":libadb")
project(":libadb").projectDir = file("vendor/libadb")
