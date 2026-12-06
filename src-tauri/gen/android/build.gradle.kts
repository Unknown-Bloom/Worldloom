@file:Suppress("DEPRECATION") // 工程仍用旧 DSL（android.newDsl=false），只能用 BaseExtension

buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:9.5.2")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.10")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

// tauri-android 是上游随 crate 分发的模块，仍以 Java 8 为目标，
// AGP 9 每次编译都会刷 "source value 8 is obsolete"。只抬高这一个子工程，
// app 自己的兼容级别在 app/build.gradle.kts 里显式声明。
project(":tauri-android") {
    afterEvaluate {
        val android = extensions.findByName("android")
        if (android is com.android.build.gradle.BaseExtension) {
            android.compileOptions.sourceCompatibility = JavaVersion.VERSION_17
            android.compileOptions.targetCompatibility = JavaVersion.VERSION_17
        }
        // Kotlin 侧必须与 Java 侧一致，否则 Gradle 会直接判不一致并失败。
        tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
            compilerOptions.jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        }
    }
}

tasks.register("clean").configure {
    delete("build")
}

