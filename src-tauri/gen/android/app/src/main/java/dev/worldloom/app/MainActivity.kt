package dev.worldloom.app

import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    // 应用从 API 35 起强制 edge-to-edge：WebView 会一直画到状态栏下面，
    // 而 Android WebView 的 env(safe-area-inset-top) 在多数机器上是 0，
    // 只靠 CSS 挡不住。这里按系统栏实际 insets 给内容容器留出安全区，
    // 顶部标题就不会再和状态栏时间叠在一起。
    WindowCompat.getInsetsController(window, window.decorView).apply {
      isAppearanceLightStatusBars = true
      isAppearanceLightNavigationBars = true
    }
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      // 不消费 insets：输入法弹出的 resize 行为仍交给系统处理。
      insets
    }
    ViewCompat.requestApplyInsets(content)
  }
}
