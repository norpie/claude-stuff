package local.claude.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import org.json.JSONObject

/**
 * The Android notifications for the hubs' notifications. The Rust side decides what to show and
 * hands over a post as JSON; this draws it. Both [NotifierPlugin] and [AnswerReceiver] use it, the
 * receiver also in a process the Rust side isn't running in. A notification's tag is the post's
 * `tag`, its int id is fixed.
 */
object Notices {
  const val ID = 2
  const val ACTION_ANSWER = "local.claude.app.ANSWER"
  const val REPLY_KEY = "answer"

  private const val QUESTIONS = "questions"
  private const val TURNS = "turns"
  private const val NOTIFY = "notify"
  private const val REVIEW = "review"

  fun createChannels(context: Context) {
    if (Build.VERSION.SDK_INT < 26) return
    val manager = context.getSystemService(NotificationManager::class.java)
    fun channel(id: String, name: Int, about: Int, importance: Int) {
      val c = NotificationChannel(id, context.getString(name), importance)
      c.description = context.getString(about)
      manager.createNotificationChannel(c)
    }
    channel(QUESTIONS, R.string.questions_channel, R.string.questions_channel_about, NotificationManager.IMPORTANCE_HIGH)
    channel(TURNS, R.string.turns_channel, R.string.turns_channel_about, NotificationManager.IMPORTANCE_DEFAULT)
    channel(NOTIFY, R.string.notify_channel, R.string.notify_channel_about, NotificationManager.IMPORTANCE_DEFAULT)
    channel(REVIEW, R.string.review_channel, R.string.review_channel_about, NotificationManager.IMPORTANCE_DEFAULT)
  }

  fun post(context: Context, post: JSONObject) {
    createChannels(context)
    val tag = post.getString("tag")
    val kind = post.getString("kind")
    val link = post.getString("link")
    val question = kind == "question"
    val builder = NotificationCompat.Builder(context, channelOf(kind))
      .setSmallIcon(android.R.drawable.stat_notify_chat)
      .setContentTitle(post.getString("title"))
      .setContentText(post.getString("text"))
      .setStyle(NotificationCompat.BigTextStyle().bigText(post.getString("text")))
      .setSubText(if (post.isNull("error")) post.getString("sub_text") else post.getString("error"))
      .setWhen(post.getLong("at_ms"))
      .setShowWhen(true)
      .setAutoCancel(true)
      .setOnlyAlertOnce(true)
      .setCategory(if (question) NotificationCompat.CATEGORY_MESSAGE else NotificationCompat.CATEGORY_STATUS)
      .setPriority(if (question) NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT)
      .setContentIntent(openIntent(context, tag, link))
    if (question && !post.isNull("question_id")) {
      val buttons = post.getJSONArray("buttons")
      for (i in 0 until buttons.length()) {
        val label = buttons.getString(i)
        val intent = answerIntent(context, post).putExtra("label", label)
        val pending = PendingIntent.getBroadcast(
          context, code(tag, i), intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        builder.addAction(NotificationCompat.Action.Builder(0, label, pending).build())
      }
      if (post.getBoolean("reply")) {
        val remote = RemoteInput.Builder(REPLY_KEY).setLabel(context.getString(R.string.other)).build()
        // A reply needs a mutable intent for Android to fill the text in.
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val pending = PendingIntent.getBroadcast(context, code(tag, 3), answerIntent(context, post), flags)
        builder.addAction(
          NotificationCompat.Action.Builder(0, context.getString(R.string.other), pending)
            .addRemoteInput(remote)
            .setAllowGeneratedReplies(false)
            .build()
        )
      }
    }
    context.getSystemService(NotificationManager::class.java).notify(tag, ID, builder.build())
  }

  fun cancel(context: Context, tag: String) {
    context.getSystemService(NotificationManager::class.java).cancel(tag, ID)
  }

  /** The notification as it stands, without its buttons and with `status` as its sub text. */
  fun restate(context: Context, tag: String, status: Int) {
    val manager = context.getSystemService(NotificationManager::class.java)
    val shown = manager.activeNotifications.firstOrNull { it.id == ID && it.tag == tag }
    if (shown == null) {
      // The reply already took it down; nothing to restate.
      return
    }
    val rebuilt = Notification.Builder.recoverBuilder(context, shown.notification)
      .setActions()
      .setSubText(context.getString(status))
      .setOnlyAlertOnce(true)
      .build()
    manager.notify(tag, ID, rebuilt)
  }

  private fun channelOf(kind: String) = when (kind) {
    "question" -> QUESTIONS
    "turn" -> TURNS
    "review" -> REVIEW
    else -> NOTIFY
  }

  private fun code(tag: String, index: Int) = tag.hashCode() * 4 + index

  private fun openIntent(context: Context, tag: String, link: String): PendingIntent {
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(link))
      .setClass(context, MainActivity::class.java)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
    return PendingIntent.getActivity(context, code(tag, 2), intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
  }

  private fun answerIntent(context: Context, post: JSONObject): Intent =
    Intent(ACTION_ANSWER)
      .setClass(context, AnswerReceiver::class.java)
      .putExtra("tag", post.getString("tag"))
      .putExtra("hub_id", post.getString("hub_id"))
      .putExtra("session_id", post.getString("session_id"))
      .putExtra("question_id", post.getString("question_id"))
}
