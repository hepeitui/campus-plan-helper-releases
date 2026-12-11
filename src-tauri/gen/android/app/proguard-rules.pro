# 应用层混淆规则扩展入口，由发布构建的 proguardFiles 收集。
# 当前仅保留模板说明，不额外开放 JavaScript 接口或改变源码信息保留策略。
# 在此添加本项目专用的 ProGuard 规则。
# 可以通过 build.gradle 中的 proguardFiles 设置
# 指定要应用哪些配置文件。
#
# 有关详细信息，请参阅
#   http://developer.android.com/guide/developing/tools/proguard.html

# 如果项目在 WebView 中使用 JavaScript，请取消下方规则的注释，
# 并在规则中填写 JavaScript 接口类的
# 全限定名：
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# 取消下方规则的注释，可保留行号信息，
# 方便调试时查看堆栈跟踪。
#-keepattributes SourceFile,LineNumberTable

# 如果保留了行号信息，可取消下方规则的注释，
# 以隐藏原始源文件名。
#-renamesourcefileattribute SourceFile