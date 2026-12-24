package local.claude.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Intent
import android.os.Build
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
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

@InvokeArg
class SaveArgs {
  lateinit var path: String
  lateinit var name: String
  lateinit var mime: String
  var install: Boolean = false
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
    Notices.cancelDownloadProgress(activity)
    invoke.resolve()
  }

  @Command
  fun post(invoke: Invoke) {
    Notices.post(activity, invoke.getArgs())
    invoke.resolve()
  }

  @Command
  fun download(invoke: Invoke) {
    Notices.download(activity, invoke.getArgs())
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

  /**
   * Copies a file into the Downloads folder and resolves `{ uri, name }`, `name` being what
   * MediaStore called it (a taken name gets a number); with `install` it then opens the saved
   * file, which for an APK starts the installer.
   */
  @Command
  fun save(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
      invoke.reject("saving needs Android 10")
      return
    }
    val args = invoke.parseArgs(SaveArgs::class.java)
    val resolver = activity.contentResolver
    val values = ContentValues().apply {
      put(MediaStore.Downloads.DISPLAY_NAME, args.name)
      put(MediaStore.Downloads.MIME_TYPE, storedType(args.name))
      put(MediaStore.Downloads.IS_PENDING, 1)
    }
    var uri: Uri? = null
    try {
      uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
        ?: throw IOException("can't create the download")
      val out = resolver.openOutputStream(uri) ?: throw IOException("can't write the download")
      out.use { o -> File(args.path).inputStream().use { it.copyTo(o) } }
      values.clear()
      values.put(MediaStore.Downloads.IS_PENDING, 0)
      resolver.update(uri, values, null, null)
      val name = resolver.query(uri, arrayOf(MediaStore.Downloads.DISPLAY_NAME), null, null, null)
        ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: args.name
      if (args.install) {
        activity.startActivity(
          Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, args.mime)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        )
      }
      invoke.resolve(JSObject().put("uri", uri.toString()).put("name", name))
    } catch (e: ActivityNotFoundException) {
      invoke.reject("no app opens that file")
    } catch (e: Exception) {
      uri?.let { resolver.delete(it, null, null) }
      invoke.reject(e.message ?: "can't save the file")
    }
  }

  /**
   * The type to store a file under. MediaStore adds an extension to a name whose own one doesn't
   * belong to the type (`a.log` as text/plain becomes `a.log.txt`), but none for this fallback.
   */
  private fun storedType(name: String): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
      ?: "application/octet-stream"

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
