package local.claude.app

import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class EventHandlerArgs {
  lateinit var handler: Channel
}

/**
 * Draws the Rust side's notifications through [Notices] and reports back on [handler]: the
 * app's foreground state (`foreground`) and answers given from a notification (`answer`).
 */
@TauriPlugin
class NotifierPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun setEventHandler(invoke: Invoke) {
    handler = invoke.parseArgs(EventHandlerArgs::class.java).handler
    Notices.createChannels(activity)
    invoke.resolve()
  }

  @Command
  fun post(invoke: Invoke) {
    Notices.post(activity, invoke.getArgs())
    invoke.resolve()
  }

  @Command
  fun cancel(invoke: Invoke) {
    Notices.cancel(activity, invoke.getArgs().getString("tag"))
    invoke.resolve()
  }

  override fun onResume() {
    handler?.send(JSObject().put("event", "foreground").put("on", true))
  }

  override fun onPause() {
    handler?.send(JSObject().put("event", "foreground").put("on", false))
  }

  companion object {
    /** Set by the Rust side; the receiver reads it, and none means the Rust side isn't running. */
    @Volatile
    var handler: Channel? = null
  }
}
