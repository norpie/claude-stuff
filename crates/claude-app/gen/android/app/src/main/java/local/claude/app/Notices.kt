package local.claude.app

import android.app.DownloadManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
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

  /** The id of a group's summary; its tag is `group/<kind>`. */
  private const val SUMMARY_ID = 3

  /** A download's, apart from [ID] so that [activeTags] and the summaries leave it alone. */
  private const val DOWNLOAD_ID = 4
  private const val ACTION_DISMISSED = "local.claude.app.DOWNLOAD_DISMISSED"
  const val EXTRA_TAG = "tag"

  /** A progress notification goes by itself this long after its last update, should the process die. */
  private const val PROGRESS_TIMEOUT_MS = 60_000L

  /**
   * Set on an end: an update with no timeout can leave the progress one's alarm standing, which
   * would take the finished notification down.
   */
  private const val END_TIMEOUT_MS = 365L * 24 * 60 * 60 * 1000
  const val ACTION_ANSWER = "local.claude.app.ANSWER"
  const val REPLY_KEY = "answer"

  private const val QUESTIONS = "questions"
  private const val TURNS = "turns"
  private const val NOTIFY = "notify"
  private const val REVIEW = "review"
  private const val DOWNLOADS = "downloads"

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
    val downloads = NotificationChannel(
      DOWNLOADS, context.getString(R.string.downloads_channel), NotificationManager.IMPORTANCE_LOW,
    )
    downloads.description = context.getString(R.string.downloads_channel_about)
    downloads.setShowBadge(false)
    manager.createNotificationChannel(downloads)
  }

  /** Tags of the downloads whose progress the user swiped away. */
  private val dismissed = mutableSetOf<String>()

  fun dismissDownload(tag: String) {
    synchronized(dismissed) { dismissed.add(tag) }
  }

  /** Draws a download's notice: its progress, or how it ended. */
  fun download(context: Context, notice: JSONObject) {
    createChannels(context)
    val tag = notice.getString("tag")
    val state = notice.getString("state")
    val progress = state == "progress"
    synchronized(dismissed) {
      if (!progress || notice.getBoolean("first")) dismissed.remove(tag)
      else if (tag in dismissed) return
    }
    // An image saved from the viewer has none.
    val link = if (notice.isNull("link")) null else notice.getString("link")
    val builder = NotificationCompat.Builder(context, DOWNLOADS)
      .setContentTitle(notice.getString("title"))
      .setContentText(notice.getString("text"))
      .setGroup("claude.downloads")
      .setOnlyAlertOnce(true)
      .setSilent(true)
    if (progress) {
      val known = !notice.isNull("percent")
      val dismiss = Intent(ACTION_DISMISSED)
        .setClass(context, DownloadDismissedReceiver::class.java)
        .putExtra(EXTRA_TAG, tag)
      builder
        .setSmallIcon(android.R.drawable.stat_sys_download)
        .setProgress(100, if (known) notice.getInt("percent") else 0, !known)
        .setCategory(NotificationCompat.CATEGORY_PROGRESS)
        .setContentIntent(openIntent(context, tag, link))
        .setDeleteIntent(
          PendingIntent.getBroadcast(
            context, code(tag, 0), dismiss, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
          )
        )
        .setTimeoutAfter(PROGRESS_TIMEOUT_MS)
    } else {
      val saved = state == "done" && !notice.isNull("uri")
      builder
        .setSmallIcon(
          if (state == "done") android.R.drawable.stat_sys_download_done else android.R.drawable.stat_notify_error
        )
        .setStyle(NotificationCompat.BigTextStyle().bigText(notice.getString("text")))
        .setAutoCancel(true)
        .setContentIntent(
          if (saved) fileIntent(context, tag, notice.getString("uri"), notice.getString("mime"))
          else openIntent(context, tag, link)
        )
        .setTimeoutAfter(END_TIMEOUT_MS)
    }
    context.getSystemService(NotificationManager::class.java).notify(tag, DOWNLOAD_ID, builder.build())
  }

  /** Takes down the progress notifications an earlier process left. */
  fun cancelDownloadProgress(context: Context) {
    val manager = context.getSystemService(NotificationManager::class.java)
    manager.activeNotifications
      .filter { it.id == DOWNLOAD_ID && it.notification.extras.getInt(Notification.EXTRA_PROGRESS_MAX) > 0 }
      .forEach { manager.cancel(it.tag, DOWNLOAD_ID) }
  }

  /** Opens a saved file, or the Downloads list when no app opens its type. */
  private fun fileIntent(context: Context, tag: String, uri: String, mime: String): PendingIntent {
    var intent = Intent(Intent.ACTION_VIEW)
      .setDataAndType(Uri.parse(uri), mime)
      .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    if (intent.resolveActivity(context.packageManager) == null) {
      intent = Intent(DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    return PendingIntent.getActivity(
      context, code(tag, 1), intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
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
      .setGroup(groupOf(kind))
      .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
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
    note(tag, groupOf(kind))
    refreshSummary(context, kindOf(kind))
  }

  fun cancel(context: Context, tag: String) {
    context.getSystemService(NotificationManager::class.java).cancel(tag, ID)
    note(tag, null)
    for (kind in KINDS) refreshSummary(context, kind)
  }

  /**
   * Tags posted (with their group) or cancelled (null) in the last few seconds. Android applies a post
   * or a cancel later than the call returns, so `activeNotifications` can still miss a post or list a
   * cancelled one; unpairing cancels several in a row.
   */
  private val recent = mutableMapOf<String, Pair<Long, String?>>()
  private const val RECENT_MS = 5000L

  private fun note(tag: String, group: String?) = synchronized(recent) {
    recent[tag] = System.currentTimeMillis() to group
  }

  /** The tags of the notifications this app shows now, not counting the group summaries. */
  fun activeTags(context: Context): List<String> =
    context.getSystemService(NotificationManager::class.java).activeNotifications
      .filter { it.id == ID }
      .mapNotNull { it.tag }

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

  private val KINDS = listOf(QUESTIONS, TURNS, NOTIFY, REVIEW)

  private fun kindOf(kind: String) = when (kind) {
    "question" -> QUESTIONS
    "turn" -> TURNS
    "review" -> REVIEW
    else -> NOTIFY
  }

  private fun groupOf(kind: String) = "claude.${kindOf(kind)}"

  /**
   * Posts the group's summary once two of its notifications stand and keeps it until none do: Android
   * cancels a group's children with its summary, so taking it down over one child would take the child
   * too. The count comes from what Android shows, so it holds without the Rust side, corrected by
   * `recent`.
   */
  private fun refreshSummary(context: Context, kind: String) {
    val manager = context.getSystemService(NotificationManager::class.java)
    val group = "claude.$kind"
    val summary = "group/$kind"
    val active = manager.activeNotifications
    val tags = active
      .filter { it.id == ID && it.notification.group == group }
      .mapNotNull { it.tag }
      .toMutableSet()
    synchronized(recent) {
      val since = System.currentTimeMillis() - RECENT_MS
      recent.values.removeAll { it.first < since }
      for ((tag, change) in recent) if (change.second == group) tags.add(tag) else tags.remove(tag)
    }
    if (tags.isEmpty()) {
      manager.cancel(summary, SUMMARY_ID)
      return
    }
    val shown = active.any { it.id == SUMMARY_ID && it.tag == summary }
    if (tags.size < 2 && !shown) return
    createChannels(context)
    val title = when (kind) {
      QUESTIONS -> R.string.group_questions
      TURNS -> R.string.group_turns
      REVIEW -> R.string.group_review
      else -> R.string.group_notify
    }
    val open = openIntent(context, summary, if (kind == REVIEW) "claude-app://queue" else "claude-app://home")
    val built = NotificationCompat.Builder(context, kind)
      .setSmallIcon(android.R.drawable.stat_notify_chat)
      .setContentTitle(context.getString(title, tags.size))
      .setGroup(group)
      .setGroupSummary(true)
      .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
      .setOnlyAlertOnce(true)
      .setContentIntent(open)
      .build()
    manager.notify(summary, SUMMARY_ID, built)
  }

  private fun channelOf(kind: String) = when (kind) {
    "question" -> QUESTIONS
    "turn" -> TURNS
    "review" -> REVIEW
    else -> NOTIFY
  }

  private fun code(tag: String, index: Int) = tag.hashCode() * 4 + index

  private fun openIntent(context: Context, tag: String, link: String?): PendingIntent {
    val view = link?.let { Intent(Intent.ACTION_VIEW, Uri.parse(it)) }
    val intent = (view ?: Intent(Intent.ACTION_MAIN))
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

/** A swipe on a download's progress notification: its later updates are dropped. */
class DownloadDismissedReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    Notices.dismissDownload(intent.getStringExtra(Notices.EXTRA_TAG) ?: return)
  }
}
