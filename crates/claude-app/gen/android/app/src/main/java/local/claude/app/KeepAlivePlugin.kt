package local.claude.app

import android.app.Activity
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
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
      invoke.resolve()
    } catch (e: Exception) {
      // Android 12+ refuses a start from the background; the next start in the foreground does it.
      Log.w(TAG, "could not start the service", e)
      invoke.reject(e.toString())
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
  }
}
