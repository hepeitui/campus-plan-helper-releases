// 配置 Android 工程共用的 Gradle、Kotlin 构建插件与依赖仓库。
// clean 任务仅移除工程 build 产物，不删除工程源码或平台插件。
buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:9.3.1")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.10")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

tasks.register("clean").configure {
    delete("build")
}

