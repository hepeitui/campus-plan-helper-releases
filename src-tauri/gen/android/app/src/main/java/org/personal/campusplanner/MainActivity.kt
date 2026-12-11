// Android 应用 Activity 入口，在 Tauri 容器创建前启用边到边显示。
// 其余 WebView 与原生生命周期继续交由 TauriActivity 管理。
package org.personal.campusplanner

import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  // 在父类创建 Tauri 界面前启用边到边显示，再继续正常的 Activity 初始化。
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
