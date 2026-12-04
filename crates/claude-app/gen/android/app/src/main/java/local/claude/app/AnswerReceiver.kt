package local.claude.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.app.RemoteInput
import app.tauri.plugin.JSObject

/**
 * An answer button or the reply field of a question's notification. The notification goes to a
 * quiet "sending" state (Android wants an update after a reply) and the answer goes to the Rust
 * side through [NotifierPlugin]'s handler. With no handler the process was started for this
 * broadcast alone, so the notification says to open the app, whose tap opens the question.
 */
class AnswerReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val tag = intent.getStringExtra("tag") ?: return
    val typed = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(Notices.REPLY_KEY)?.toString()
    val label = intent.getStringExtra("label")
    val handler = NotifierPlugin.handler
    if (handler == null || (typed == null && label == null)) {
      Log.w(TAG, "no Rust side for the answer to $tag")
      Notices.restate(context, tag, R.string.open_to_answer)
      return
    }
    Notices.restate(context, tag, R.string.sending)
    val event = JSObject()
      .put("event", "answer")
      .put("tag", tag)
      .put("hub_id", intent.getStringExtra("hub_id"))
      .put("session_id", intent.getStringExtra("session_id"))
      .put("question_id", intent.getStringExtra("question_id"))
    if (typed != null) event.put("text", typed) else event.put("label", label)
    handler.send(event)
  }

  private companion object {
    const val TAG = "claude-app"
  }
}
