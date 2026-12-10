package local.claude.app

import android.content.Context
import android.os.SystemClock
import android.view.KeyEvent
import android.webkit.JavascriptInterface
import android.widget.FrameLayout

/**
 * Enter presses on a physical keyboard. The page can't recognise them: keyboard apps send their own
 * Enter with or without a scan code, and some replace the physical one with theirs. Android shows a
 * device's key to the views before the keyboard app gets it, and never shows them the app's own there.
 */
class HardwareEnter {
  private class Press(val number: Int, val repeat: Boolean, val at: Long)

  @Volatile private var last = Press(0, false, 0)

  /** With a modifier it isn't noted, so it can't send whatever the keyboard app makes of it. */
  fun note(event: KeyEvent) {
    val enter = event.keyCode == KeyEvent.KEYCODE_ENTER || event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
    if (!enter || event.action != KeyEvent.ACTION_DOWN || !event.hasNoModifiers()) return
    if (event.device?.isVirtual != false) return
    last = Press(last.number + 1, event.repeatCount > 0, event.eventTime)
  }

  /** The number of the latest press, negative for a held key's repeat; 0 when there is none just now. */
  @JavascriptInterface
  fun latest(): Int {
    val press = last
    if (press.number == 0 || SystemClock.uptimeMillis() - press.at > RECENT_MS) return 0
    return if (press.repeat) -press.number else press.number
  }

  /** Holds the WebView and notes the keys on their way to it. */
  class Frame(context: Context, private val enter: HardwareEnter) : FrameLayout(context) {
    override fun dispatchKeyEventPreIme(event: KeyEvent): Boolean {
      enter.note(event)
      return super.dispatchKeyEventPreIme(event)
    }
  }

  private companion object {
    const val RECENT_MS = 500L
  }
}
