package local.claude.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONArray

@InvokeArg
class EventHandlerArgs {
  lateinit var handler: Channel
}

@InvokeArg
class OpenArgs {
  lateinit var url: String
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

  /** The tags of the notifications shown now: `{ tags: [..] }`. */
  @Command
  fun active(invoke: Invoke) {
    invoke.resolve(JSObject().put("tags", JSONArray(Notices.activeTags(activity))))
  }

  /** Opens an http or https link in the user's browser; nothing else is opened. */
  @Command
  fun open(invoke: Invoke) {
    val url = invoke.parseArgs(OpenArgs::class.java).url
    val uri = Uri.parse(url)
    if (uri.scheme != "http" && uri.scheme != "https") {
      invoke.reject("only http and https links open")
      return
    }
    try {
      activity.startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
      invoke.resolve()
    } catch (e: ActivityNotFoundException) {
      invoke.reject("no app opens that link")
    }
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
