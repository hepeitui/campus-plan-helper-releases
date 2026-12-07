// 构建工程内的 Kotlin Gradle 插件，将 rust 插件标识绑定到 RustPlugin 实现。
// 使用 Gradle API 与 Android 构建插件类型，供应用打包任务接入原生库编译。
plugins {
    `kotlin-dsl`
}

gradlePlugin {
    plugins {
        create("pluginsForCoolKids") {
            id = "rust"
            implementationClass = "RustPlugin"
        }
    }
}

repositories {
    google()
    mavenCentral()
}

dependencies {
    compileOnly(gradleApi())
    implementation("com.android.tools.build:gradle:9.3.1")
}

