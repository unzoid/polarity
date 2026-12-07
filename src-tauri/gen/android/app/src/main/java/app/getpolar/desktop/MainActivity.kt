package app.getpolar.desktop

import android.app.Activity
import android.app.UiModeManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowManager
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONArray
import org.json.JSONObject

class MainActivity : TauriActivity() {
  private var webView: WebView? = null
  // The payload of the notification that started the app or was clicked (NotesWorker.kt), until the page takes it.
  private var launchNote: String? = null
  private var pageHearsNotes = false

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    keepAboveKeyboard()
    // Makes the app's own folder on each storage volume (an SD card), which downloads may be moved to
    // without a storage permission (downloads_volumes in src-tauri/src/downloads.rs lists them).
    runCatching { getExternalFilesDirs(null) }
    launchNote = intent?.getStringExtra(Notes.EXTRA)
    // Recreated (turned, resized): the link that started it was already handed over.
    if (savedInstanceState == null) IncomingLinks.offer(intent)
  }

  // A link opened or a notification clicked while Polarity runs (the activity is singleTask): to the page at
  // once, once it listens.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (IncomingLinks.offer(intent)) deliverLinks()
    intent.getStringExtra(Notes.EXTRA)?.let {
      launchNote = it
      deliverNote()
    }
  }

  // A notification's payload as a `polar-note` event, into the page's main frame only, as links are.
  fun deliverNote(fromPage: Boolean = false) {
    if (fromPage) pageHearsNotes = true
    if (!pageHearsNotes) return
    val payload = launchNote ?: return
    launchNote = null
    webView?.evaluateJavascript("window.dispatchEvent(new CustomEvent('polar-note', { detail: ${JSONObject.quote(payload)} }))", null)
  }

  private var pageListens = false

  // Into the page's main frame only (evaluateJavascript): an embedded frame (a YouTube player) sees
  // polarDevice too, so links are never returned from a call it could make.
  fun deliverLinks(fromPage: Boolean = false) {
    if (fromPage) pageListens = true
    if (!pageListens) return
    val links = IncomingLinks.take() ?: return
    webView?.evaluateJavascript("window.dispatchEvent(new CustomEvent('polar-deep-link', { detail: $links }))", null)
  }

  // Android 14 and later's back gesture, step by step into the page's main frame as `polar-back` events
  // (src/lib/platform/back.ts onPredictiveBack, #483), so the page moves with the finger. On only while the page
  // hears it; it then takes every Back, a press too, ahead of Tauri's back button event (AppPlugin), which has
  // no steps. Off, Back goes to Tauri's callback as before. Android 13 and older send only the press.
  private val predictiveBack = object : OnBackPressedCallback(false) {
    private var moving = false

    override fun handleOnBackStarted(backEvent: BackEventCompat) {
      moving = true
      sendBack("begin", backEvent.progress)
    }

    override fun handleOnBackProgressed(backEvent: BackEventCompat) {
      if (moving) sendBack("move", backEvent.progress)
    }

    override fun handleOnBackCancelled() {
      if (moving) sendBack("cancel", 0f)
      moving = false
    }

    override fun handleOnBackPressed() {
      moving = false
      sendBack("back", 1f)
    }
  }

  private fun sendBack(phase: String, progress: Float) {
    val step = JSONObject().put("phase", phase).put("progress", progress.toDouble())
    webView?.evaluateJavascript("window.dispatchEvent(new CustomEvent('polar-back', { detail: $step }))", null)
  }

  fun setPredictiveBack(on: Boolean) {
    predictiveBack.isEnabled = on
    if (on) putPredictiveBackOnTop()
  }

  // The dispatcher asks the callback added last first. Tauri's is tied to the activity's lifecycle, so it is added
  // again each time the activity starts: this one goes back above it once the activity is resumed.
  private fun putPredictiveBackOnTop() {
    predictiveBack.remove()
    onBackPressedDispatcher.addCallback(predictiveBack)
  }

  override fun onResume() {
    super.onResume()
    if (predictiveBack.isEnabled) putPredictiveBackOnTop()
  }

  // The torrent engine never runs unseen (#207, src-tauri/src/torrent.rs): after half a minute in the
  // background it stops, whatever is playing. Coming back sooner keeps it. The playback service (#461,
  // PlaybackService.kt) keeps the app running for mpv's sound, not for the engine.
  private val background = Handler(Looper.getMainLooper())
  private val stopTorrents = Runnable { TorrentEngine.background() }

  override fun onStop() {
    super.onStop()
    background.postDelayed(stopTorrents, TORRENT_GRACE_MS)
  }

  override fun onStart() {
    super.onStart()
    background.removeCallbacks(stopTorrents)
  }

  // Edge to edge, the system no longer shrinks the window for the on-screen keyboard (adjustResize is
  // ignored from Android 15), so the web view is made to end at the keyboard's top here: the page gets
  // shorter and the focused field scrolls into view (src/lib/ui/keyboard.ts). The part the navigation bar
  // already covers is left out: the page's CSS pads for it (env(safe-area-inset-bottom)).
  private fun keepAboveKeyboard() {
    val content = findViewById<android.view.View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars()).bottom
      view.setPadding(0, 0, 0, (ime - bars).coerceAtLeast(0))
      insets
    }
  }

  // The web view arrives here (from wry); mpv's picture goes in a SurfaceView behind it, which shows
  // through while the page is transparent (playing). See src-tauri/src/player/android.rs.
  override fun setContentView(view: View?) {
    if (view == null) return super.setContentView(view)
    val stack = FrameLayout(this)
    val video = SurfaceView(this)
    video.holder.addCallback(MpvSurface)
    stack.addView(video, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
    stack.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
    super.setContentView(stack)
  }

  // Runs before the first page loads, so the interface can read it while it starts (src/lib/platform/device.ts).
  override fun onWebViewCreate(webView: WebView) {
    // The interface never zooms (#176): a pinch in the player is Fit / Fill, elsewhere nothing. Text size
    // (the web view's textZoom) is separate and still follows the system setting.
    webView.settings.setSupportZoom(false)
    webView.settings.builtInZoomControls = false
    webView.settings.displayZoomControls = false
    // A JavaScript interface is visible to every frame in the page, a trailer's YouTube frame too. So it only
    // answers isTv(); what changes the window (leave, immersive) or the app (links) comes as a message, which the
    // web view hands over only from the app's own pages. A web view too old for that keeps the calls on the interface.
    if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
      webView.addJavascriptInterface(PolarDevice(this, isTelevision()), "polarDevice")
      webView.addJavascriptInterface(PolarNotes(this), "polarNotes")
      WebViewCompat.addWebMessageListener(webView, "polarActions", appOrigins(), DeviceActions(this))
    } else {
      webView.addJavascriptInterface(PolarDeviceWithActions(this, isTelevision()), "polarDevice")
      webView.addJavascriptInterface(PolarNotesWithActions(this), "polarNotes")
    }
    this.webView = webView
  }

  // The app's pages as Tauri serves them on Android. A debug build may load them from a dev server on any
  // address instead (`tauri android dev`), so it takes messages from any page.
  private fun appOrigins(): Set<String> =
    if (BuildConfig.DEBUG) setOf("*") else setOf("http://tauri.localhost", "https://tauri.localhost")

  private fun isTelevision(): Boolean {
    val uiMode = getSystemService(UI_MODE_SERVICE) as? UiModeManager
    return uiMode?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION ||
      packageManager.hasSystemFeature("android.software.leanback")
  }
}

private const val TORRENT_GRACE_MS = 30_000L

/** Stops the torrent engine in Rust (src-tauri/src/torrent.rs) when the app has been away too long. */
object TorrentEngine {
  external fun background()
}

/** What every frame of the web view may read: whether this is a TV, on mobile data, in battery saver. */
open class PolarDevice(private val context: Context, private val tv: Boolean) {
  @JavascriptInterface
  fun isTv(): Boolean = tv

  // Torrent sources don't start on mobile data unless the user allows it (#207, src/lib/playback/torrent.ts).
  // A network that is mobile data and nothing else; Wi-Fi or Ethernet (also under a VPN) isn't.
  @JavascriptInterface
  fun onMobileData(): Boolean {
    val connectivity = context.getSystemService(ConnectivityManager::class.java) ?: return false
    val caps = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return false
    return caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) &&
      !caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
      !caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
  }

  // Nothing is shared after playback while battery saver is on (#207).
  @JavascriptInterface
  fun batterySaver(): Boolean = context.getSystemService(PowerManager::class.java)?.isPowerSaveMode == true

  // Where the player's brightness swipe starts (src/lib/platform/brightness.ts), 0 to 1: the level the player set on
  // this window, else the system's (readable without a permission; its scale is 0 to 255 on most devices).
  @JavascriptInterface
  fun brightness(): Float {
    val own = (context as? Activity)?.window?.attributes?.screenBrightness ?: -1f
    if (own >= 0f) return own
    val system = try {
      Settings.System.getInt(context.contentResolver, Settings.System.SCREEN_BRIGHTNESS)
    } catch (e: Settings.SettingNotFoundException) {
      return 0.5f
    }
    return (system / 255f).coerceIn(0f, 1f)
  }
}

/**
 * The window and app changes, as messages from the app's own pages (src/lib/platform/back.ts, deepLinks.ts):
 * `leave`, `immersive:on|off`, `awake:on|off`, `links-ready`, `stremio-links:on|off`, `predictive-back:on|off`,
 * `brightness:<0 to 1>|off`, and
 * notifications' `notes:…` (NotesWorker.kt).
 */
class DeviceActions(private val activity: MainActivity) : WebViewCompat.WebMessageListener {
  override fun onPostMessage(view: WebView, message: WebMessageCompat, sourceOrigin: Uri, isMainFrame: Boolean, replyProxy: JavaScriptReplyProxy) {
    if (!isMainFrame) return
    val data = message.data ?: return
    when (data) {
      "leave" -> leave(activity)
      "immersive:on" -> immersive(activity, true)
      "immersive:off" -> immersive(activity, false)
      "awake:on" -> keepAwake(activity, true)
      "awake:off" -> keepAwake(activity, false)
      "links-ready" -> linksReady(activity)
      "stremio-links:on" -> setStremioLinks(activity, true)
      "stremio-links:off" -> setStremioLinks(activity, false)
      "predictive-back:on" -> activity.runOnUiThread { activity.setPredictiveBack(true) }
      "predictive-back:off" -> activity.runOnUiThread { activity.setPredictiveBack(false) }
      "brightness:off" -> setBrightness(activity, null)
      else ->
        if (data.startsWith("notes:")) noteAction(activity, data.removePrefix("notes:"))
        else if (data.startsWith("brightness:")) data.removePrefix("brightness:").toFloatOrNull()?.let { setBrightness(activity, it) }
    }
  }
}

/** A web view without message listeners: the window and app changes stay on the interface. */
class PolarDeviceWithActions(private val activity: Activity, tv: Boolean) : PolarDevice(activity, tv) {
  @JavascriptInterface
  fun leave() = leave(activity)

  @JavascriptInterface
  fun immersive(on: Boolean) = immersive(activity, on)

  @JavascriptInterface
  fun keepAwake(on: Boolean) = keepAwake(activity, on)

  @JavascriptInterface
  fun linksReady() = linksReady(activity)

  @JavascriptInterface
  fun setStremioLinks(on: Boolean) = setStremioLinks(activity, on)

  // Below 0: back to the system's brightness.
  @JavascriptInterface
  fun setBrightness(level: Float) = setBrightness(activity, if (level < 0f) null else level)
}

// Back at the root (src/lib/platform/back.ts): to the background, as Android 12 and later do for a
// launcher's activity. Ending the process instead ran its exit handlers under the web view's render
// threads, which crashed.
private fun leave(activity: Activity) {
  activity.runOnUiThread { activity.moveTaskToBack(true) }
}

// The player open (src/lib/platform/back.ts, #178): the status and navigation bars hide, and a swipe from
// the edge shows them for a moment. Closed, they come back.
private fun immersive(activity: Activity, on: Boolean) {
  activity.runOnUiThread {
    val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
    bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    if (on) bars.hide(WindowInsetsCompat.Type.systemBars()) else bars.show(WindowInsetsCompat.Type.systemBars())
  }
}

// A video playing (src/lib/platform/back.ts): the screen stays on, as it does in other video apps. Paused or
// closed, it dims and locks on its own again.
private fun keepAwake(activity: Activity, on: Boolean) {
  activity.runOnUiThread {
    if (on) activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
  }
}

// The player's swipe on the left half (src/lib/platform/brightness.ts): this window's own brightness, which needs no
// permission and holds only while the app is in front (the system's comes back in the background by itself). Null
// gives the system's back, as when the player closes. Never quite 0, which some screens take as off.
private fun setBrightness(activity: Activity, level: Float?) {
  activity.runOnUiThread {
    val attributes = activity.window.attributes
    attributes.screenBrightness = level?.coerceIn(0.01f, 1f) ?: WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
    activity.window.attributes = attributes
  }
}

// The page listens for stremio:// links (#163): the ones waiting come as a `polar-deep-link` event
// (MainActivity.deliverLinks), untrusted text for src/lib/deepLink.
private fun linksReady(activity: Activity) {
  (activity as? MainActivity)?.let { main -> activity.runOnUiThread { main.deliverLinks(fromPage = true) } }
}

// Settings → Add-ons → Open Stremio links in Polarity (#163): the activity alias that receives them
// (AndroidManifest.xml) is off until this turns it on. With Stremio installed too, Android asks which app.
private fun setStremioLinks(activity: Activity, on: Boolean) {
  val alias = ComponentName(activity.packageName, "app.getpolar.desktop.StremioLinks")
  val state = if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED
  activity.packageManager.setComponentEnabledSetting(alias, state, PackageManager.DONT_KILL_APP)
}

/**
 * Links meant for Stremio that reached the activity (#163), kept until the page takes them: the one
 * that started the app comes before the page listens. Only stremio:// links, not too long, latest few.
 * And a TV's QR code (#133), `polarity://tv-sign-in/<code>`, the one Polarity link a phone receives
 * (AndroidManifest.xml); the page parses it (src/lib/deepLink) and only asks.
 */
object IncomingLinks {
  private const val MAX_LEN = 4096
  private const val MAX_WAITING = 8
  private val waiting = ArrayDeque<String>()

  @Synchronized
  fun offer(intent: Intent?): Boolean {
    if (intent?.action != Intent.ACTION_VIEW) return false
    val link = intent.dataString ?: return false
    val scheme = link.startsWith("stremio://", ignoreCase = true) || link.startsWith("polarity://tv-sign-in/")
    val ours = scheme && link.length <= MAX_LEN && link.all { it in '!'..'~' }
    if (!ours) return false
    waiting.addLast(link)
    while (waiting.size > MAX_WAITING) waiting.removeFirst()
    return true
  }

  /** The waiting links as a JSON array, or null when there are none. */
  @Synchronized
  fun take(): String? {
    if (waiting.isEmpty()) return null
    val links = JSONArray(waiting.toList()).toString()
    waiting.clear()
    return links
  }
}

/** Hands the video surface to mpv in Rust (src-tauri/src/player/android.rs) as it comes and goes. */
object MpvSurface : SurfaceHolder.Callback {
  @Volatile private var activeSurface: Surface? = null

  private external fun created(surface: Surface, width: Int, height: Int)
  private external fun changed(width: Int, height: Int)
  private external fun destroyed(surface: Surface)

  override fun surfaceCreated(holder: SurfaceHolder) {
    val surface = holder.surface
    activeSurface = surface
    val frame = holder.surfaceFrame
    created(surface, frame.width(), frame.height())
  }

  override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
    val surface = holder.surface
    if (activeSurface != null && activeSurface !== surface) return
    activeSurface = surface
    changed(width, height)
  }

  override fun surfaceDestroyed(holder: SurfaceHolder) {
    val surface = holder.surface
    if (activeSurface === surface) {
      setFrameRate(0f, true)
      activeSurface = null
    }
    destroyed(surface)
  }

  /**
   * Native frame-rate switching on Android 11+ (API 30+, #515): matches the display refresh rate
   * to the playing video during full-screen playback and resets to 0f on stop/destroy.
   */
  @JvmStatic
  fun setFrameRate(fps: Float, seamlessOnly: Boolean) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
    val surface = activeSurface ?: return
    if (!surface.isValid) return
    val safeFps = if (fps.isFinite() && fps > 0f) fps else 0f
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        val strategy = if (seamlessOnly) {
          Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS
        } else {
          Surface.CHANGE_FRAME_RATE_ALWAYS
        }
        surface.setFrameRate(safeFps, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, strategy)
      } else {
        surface.setFrameRate(safeFps, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE)
      }
    } catch (_: Throwable) {
      // Some TV firmwares reject unsupported rates; leave the display at its current rate.
    }
  }
}
