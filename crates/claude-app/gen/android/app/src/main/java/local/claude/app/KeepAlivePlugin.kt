package local.claude.app

import android.app.Activity
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class NetworkHandlerArgs {
  lateinit var handler: Channel
}

/** Starts and stops [HubService] for the Rust side, and tells it when the default network changes. */
@TauriPlugin
class KeepAlivePlugin(private val activity: Activity) : Plugin(activity) {
  private var callback: ConnectivityManager.NetworkCallback? = null

  @Command
  fun start(invoke: Invoke) {
    try {
      ContextCompat.startForegroundService(activity, Intent(activity, HubService::class.java))
      askForUnrestrictedBattery()
      invoke.resolve()
    } catch (e: Exception) {
      // Android 12+ refuses a start from the background; the next start in the foreground does it.
      Log.w(TAG, "could not start the service", e)
      invoke.reject(e.toString())
    }
  }

  /**
   * In Doze the hubs' connections break, foreground service or not, unless the app is exempt from
   * battery optimization (Samsung's "Unrestricted"). Asked once; the user can change it later in
   * the app's battery settings.
   */
  @SuppressLint("BatteryLife")
  private fun askForUnrestrictedBattery() {
    if (Build.VERSION.SDK_INT < 23) return
    val power = activity.getSystemService(PowerManager::class.java)
    if (power.isIgnoringBatteryOptimizations(activity.packageName)) return
    val prefs = activity.getSharedPreferences("keepalive", Context.MODE_PRIVATE)
    if (prefs.getBoolean(ASKED_BATTERY, false)) return
    prefs.edit().putBoolean(ASKED_BATTERY, true).apply()
    try {
      activity.startActivity(
        Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + activity.packageName))
      )
    } catch (e: Exception) {
      Log.w(TAG, "could not ask for the battery exemption", e)
    }
  }

  @Command
  fun stop(invoke: Invoke) {
    activity.stopService(Intent(activity, HubService::class.java))
    invoke.resolve()
  }

  /**
   * The handler hears `changed` when the default network becomes a different one (Wi-Fi back,
   * Wi-Fi to mobile data): the old sockets are dead or on the wrong path, and the client would
   * only notice at its next ping, which a sleeping phone puts off.
   */
  @Command
  fun setNetworkHandler(invoke: Invoke) {
    val handler = invoke.parseArgs(NetworkHandlerArgs::class.java).handler
    val manager = activity.applicationContext.getSystemService(ConnectivityManager::class.java)
    callback?.let { manager.unregisterNetworkCallback(it) }
    val next = object : ConnectivityManager.NetworkCallback() {
      // The first call reports the network the app started on.
      private var current: Network? = null
      private var first = true

      override fun onAvailable(network: Network) {
        val changed = !first && network != current
        first = false
        current = network
        if (changed) {
          Log.i(TAG, "default network now $network")
          handler.send(JSObject().put("event", "changed"))
        }
      }

      override fun onLost(network: Network) {
        if (network == current) current = null
        Log.i(TAG, "default network lost: $network")
      }
    }
    manager.registerDefaultNetworkCallback(next)
    callback = next
    invoke.resolve()
  }

  private companion object {
    const val TAG = "claude-app"
    const val ASKED_BATTERY = "asked_battery"
  }
}
