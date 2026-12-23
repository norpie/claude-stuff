package local.claude.app

import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private val hardwareEnter = HardwareEnter()

  // Tauri handles Back for the process's first activity only; a display size or font size change
  // makes a new one. Wry registers its handler on each.
  override val handleBackNavigation: Boolean = true

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Keep the page clear of the status and navigation bars and any cutout; the window's
    // background (the page's colour, from the theme) shows behind them. Not every WebView gives
    // the page env(safe-area-inset-*), so the page doesn't rely on it.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
    // Without the local network permission, a hub's LAN address can't be reached (only
    // Tailscale's). The dialog's close resumes the activity, which reconnects the hubs. The
    // notification permission is asked once, in the same request.
    val due = ArrayList<String>()
    if (Build.VERSION.SDK_INT >= 37 && ContextCompat.checkSelfPermission(this, LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED) {
      due.add(LOCAL_NETWORK)
    }
    val prefs = getSharedPreferences("notifications", MODE_PRIVATE)
    if (Build.VERSION.SDK_INT >= 33 && !prefs.getBoolean(ASKED_NOTIFICATIONS, false) &&
      ContextCompat.checkSelfPermission(this, NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      prefs.edit().putBoolean(ASKED_NOTIFICATIONS, true).apply()
      due.add(NOTIFICATIONS)
    }
    if (due.isNotEmpty()) {
      ActivityCompat.requestPermissions(this, due.toTypedArray(), 1)
    }
  }

  override fun setContentView(view: View?) {
    super.setContentView(HardwareEnter.Frame(this, hardwareEnter).apply { addView(view) })
  }

  override fun onWebViewCreate(webView: WebView) {
    webView.addJavascriptInterface(hardwareEnter, "HardwareEnter")
    // Otherwise the WebView moves the focus to the page's first element (Back) each time it is asked
    // for focus outside touch mode, as when a physical keyboard connects or goes.
    webView.settings.setNeedInitialFocus(false)
  }

  private companion object {
    const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
    const val NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
    const val ASKED_NOTIFICATIONS = "asked_notifications"
  }
}
