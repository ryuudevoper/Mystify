package vip.nyxz.mystify

import android.Manifest
import android.app.NativeActivity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.MediaStore
import android.provider.Settings
import android.system.Os
import android.text.InputType
import android.util.Log
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.OrientationEventListener
import android.view.Surface
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

class MainActivity : NativeActivity() {
    private lateinit var keys: Keys
    var seen = false
        private set

    private var waiting: File? = null

    private companion object {
        var watched = false
        val MUSIC = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE
    }

    override fun onCreate(state: Bundle?) {
        if (Bridge.alone) {
            Bridge.send("hand_over")
            super.onCreate(state)
            startActivity(
                Intent(this, RestartActivity::class.java).putExtra("process", android.os.Process.myPid())
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
            )
            return
        }
        // Read by the program as the name of this device, where the others are listed.
        Os.setenv("COMPUTERNAME", Settings.Global.getString(contentResolver, "device_name") ?: Build.MODEL, true)
        Bridge.activity = this
        super.onCreate(state)
        if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
        fastest()
        keys = Keys(this)
        addContentView(keys, ViewGroup.LayoutParams(1, 1))
        window.decorView.setOnApplyWindowInsetsListener { _, insets ->
            tellInsets(insets)
            insets
        }
        Bridge.listen()
        watchNetwork()
        playIfAsked(intent)
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        }
    }

    /** Without asking, Android shows an app like this at 60 pictures a second on a faster screen. */
    @Suppress("DEPRECATION")
    private fun fastest() {
        val display = windowManager.defaultDisplay ?: return
        val now = display.mode
        val best = display.supportedModes.filter { it.physicalWidth == now.physicalWidth && it.physicalHeight == now.physicalHeight }.maxByOrNull { it.refreshRate } ?: return
        window.attributes = window.attributes.apply { preferredDisplayModeId = best.modeId }
    }

    /** On mobile data, songs come in the quality chosen for that. */
    private fun watchNetwork() {
        if (watched) return
        watched = true
        applicationContext.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            private var last: Boolean? = null

            override fun onCapabilitiesChanged(network: Network, now: NetworkCapabilities) {
                val metered = !now.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                if (metered != last) Bridge.send("network", if (metered) "metered" else "free")
                last = metered
            }
        })
    }

    /** Lets the phone turn the screen again, once it has been held upright. */
    private val upright by lazy {
        object : OrientationEventListener(this) {
            override fun onOrientationChanged(angle: Int) {
                if (angle != ORIENTATION_UNKNOWN && (angle < 25 || angle > 335)) {
                    disable()
                    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                }
            }
        }
    }

    /**
     * Turns the screen on its side, or back. Lying on a table, a phone does not know how it is held and
     * would stay as it is, so it is told.
     */
    private fun rotate(side: Boolean) {
        upright.disable()
        if (side) {
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
            upright.enable()
        }
    }

    /** Hides the bars of Android. They come back for a moment with a swipe from the edge. */
    @Suppress("DEPRECATION")
    private fun whole(on: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            val bars = window.insetsController ?: return
            bars.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (on) bars.hide(WindowInsets.Type.systemBars()) else bars.show(WindowInsets.Type.systemBars())
        } else {
            val hidden = View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            val always = View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
            window.decorView.systemUiVisibility = if (on) always or hidden else always
        }
    }

    /** Play was pressed on the home screen while there was no player. */
    private fun playIfAsked(from: Intent?) {
        if (from?.getBooleanExtra("play", false) != true) return
        from.removeExtra("play")
        Bridge.send("resume")
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        playIfAsked(intent)
    }

    /** Tells the program how the phone is tilted, next to how it was held over the last seconds. */
    private val tilt = object : SensorEventListener {
        private var rest: FloatArray? = null

        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) = Unit

        @Suppress("DEPRECATION")
        override fun onSensorChanged(e: SensorEvent) {
            val (x, y) = when (windowManager.defaultDisplay.rotation) {
                Surface.ROTATION_90 -> -e.values[1] to e.values[0]
                Surface.ROTATION_180 -> -e.values[0] to -e.values[1]
                Surface.ROTATION_270 -> e.values[1] to -e.values[0]
                else -> e.values[0] to e.values[1]
            }
            val usual = rest ?: floatArrayOf(x, y).also { rest = it }
            usual[0] += (x - usual[0]) * 0.008f
            usual[1] += (y - usual[1]) * 0.008f
            Bridge.tilt((usual[0] - x) / 4.5f, (y - usual[1]) / 4.5f)
        }

        fun forget() {
            rest = null
            Bridge.tilt(0f, 0f)
        }
    }
    private var tilting = false

    private fun watchTilt(on: Boolean) {
        val sensors = getSystemService(SensorManager::class.java) ?: return
        sensors.unregisterListener(tilt)
        if (on && seen) {
            sensors.getDefaultSensor(Sensor.TYPE_GRAVITY)?.let { sensors.registerListener(tilt, it, SensorManager.SENSOR_DELAY_GAME) }
        } else {
            tilt.forget()
        }
    }

    override fun onStart() {
        super.onStart()
        seen = true
        if (tilting) watchTilt(true)
        val events = IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
        for (e in arrayOf(Intent.ACTION_POWER_CONNECTED, Intent.ACTION_POWER_DISCONNECTED, Intent.ACTION_BATTERY_LOW, Intent.ACTION_BATTERY_OKAY)) events.addAction(e)
        registerReceiver(power, events)
        tellPower()
    }

    override fun onResume() {
        super.onResume()
        val apk = waiting ?: return
        waiting = null
        if (packageManager.canRequestPackageInstalls()) install(apk) else Bridge.send("install_failed", "permission")
    }

    override fun onStop() {
        seen = false
        if (tilting) watchTilt(false)
        unregisterReceiver(power)
        super.onStop()
    }

    override fun onDestroy() {
        if (Bridge.alone) return super.onDestroy()
        Bridge.activity = null
        val goesOn = PlayerService.goesOn()
        Bridge.alone = goesOn
        // The program ends its loop, or this would wait for it for ever.
        Bridge.send("end", goesOn)
        super.onDestroy()
        if (goesOn) return
        PlayerService.running?.end()
        // The program holds on to the activity it began with, and cannot go on in another.
        android.os.Process.killProcess(android.os.Process.myPid())
    }

    @Suppress("DEPRECATION")
    private fun tellInsets(insets: WindowInsets) {
        val all = if (Build.VERSION.SDK_INT >= 30) {
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            listOf(bars.top, bars.bottom, insets.getInsets(WindowInsets.Type.ime()).bottom, bars.left, bars.right)
        } else {
            listOf(insets.systemWindowInsetTop, insets.stableInsetBottom, insets.systemWindowInsetBottom, insets.systemWindowInsetLeft, insets.systemWindowInsetRight)
        }
        Bridge.send("insets", JSONArray(all))
    }

    fun handle(m: JSONObject) {
        when {
            m.has("keyboard") -> keys.show(m.getBoolean("keyboard"))
            m.has("copy") -> clipboard().setPrimaryClip(ClipData.newPlainText("Mystify", m.getString("copy")))
            m.has("paste") -> clipboard().primaryClip?.getItemAt(0)?.coerceToText(this)?.let { Bridge.send("pasted", it.toString()) }
            m.has("open") -> startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(m.getString("open"))))
            m.has("share") -> startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, m.getString("share")), null))
            m.has("uninstall") -> startActivity(Intent(Intent.ACTION_DELETE, Uri.parse("package:$packageName")))
            m.has("picture") -> keep(File(m.getString("picture")))
            m.has("buzz") -> buzz(m.getString("buzz"))
            m.has("rotate") -> rotate(m.getBoolean("rotate"))
            m.has("needs") -> {
                val needs = m.getJSONObject("needs")
                whole(needs.getBoolean("whole"))
                if (needs.getBoolean("awake")) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                if (needs.getBoolean("tilt") != tilting) {
                    tilting = !tilting
                    watchTilt(tilting)
                }
            }
            m.has("leave") -> moveTaskToBack(true)
            m.has("music") -> if (checkSelfPermission(MUSIC) == PackageManager.PERMISSION_GRANTED) Bridge.send("music") else requestPermissions(arrayOf(MUSIC), 2)
            m.has("install") -> install(File(m.getString("install")))
        }
    }

    override fun onRequestPermissionsResult(code: Int, names: Array<String>, results: IntArray) {
        if (code == 2) Bridge.send("music", results.firstOrNull() == PackageManager.PERMISSION_GRANTED)
    }

    /** Moves a picture from the folder of the app into the gallery, and offers to send it. */
    private fun keep(file: File) {
        Thread {
            try {
                val about = ContentValues().apply {
                    put(MediaStore.Images.Media.DISPLAY_NAME, file.name)
                    put(MediaStore.Images.Media.MIME_TYPE, "image/png")
                    put(MediaStore.Images.Media.RELATIVE_PATH, "Pictures/Mystify")
                }
                val uri = contentResolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, about) ?: return@Thread
                contentResolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
                file.delete()
                val send = Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                runOnUiThread { startActivity(Intent.createChooser(send, null)) }
            } catch (e: Exception) {
                Log.w("Mystify", "the picture was not kept", e)
            }
        }.start()
    }

    /** Follows what the owner of the phone has set for touches. */
    private fun buzz(what: String) {
        val kind = when {
            what == "held" -> HapticFeedbackConstants.LONG_PRESS
            what == "done" && Build.VERSION.SDK_INT >= 30 -> HapticFeedbackConstants.CONFIRM
            else -> HapticFeedbackConstants.CLOCK_TICK
        }
        window.decorView.performHapticFeedback(kind)
    }

    private val power = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = tellPower()
    }
    private var saving: Boolean? = null

    /** Low is what Android calls low, unless it charges. */
    private fun tellPower() {
        val battery = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val level = battery?.let { it.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) * 100 / it.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1) } ?: 100
        val plugged = (battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0
        val now = (getSystemService(Context.POWER_SERVICE) as PowerManager).isPowerSaveMode || (!plugged && level in 0..20)
        if (now != saving) {
            saving = now
            Bridge.send("saving", now)
        }
    }

    private fun clipboard() = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    /** Hands an update to Android, which asks before it installs anything. */
    private fun install(apk: File) {
        if (!packageManager.canRequestPackageInstalls()) {
            // Goes on by itself once that is allowed.
            waiting = apk
            startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))
            return
        }
        Thread {
            try {
                val installer = packageManager.packageInstaller
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                params.setAppPackageName(packageName)
                installer.openSession(installer.createSession(params)).use { session ->
                    session.openWrite("mystify", 0, apk.length()).use { out ->
                        apk.inputStream().use { it.copyTo(out) }
                        session.fsync(out)
                    }
                    val done = Intent(this, InstallReceiver::class.java)
                    val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                    session.commit(PendingIntent.getBroadcast(this, 0, done, flags).intentSender)
                }
            } catch (e: Exception) {
                Bridge.send("install_failed", e.message ?: "")
            }
        }.start()
    }
}

/** Takes what the on-screen keyboard writes. The text itself stays in the program. */
private class Keys(context: Context) : View(context) {
    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    fun show(on: Boolean) {
        val input = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        if (on) {
            requestFocus()
            input.restartInput(this)
            input.showSoftInput(this, 0)
        } else {
            input.hideSoftInputFromWindow(windowToken, 0)
            clearFocus()
        }
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        info.imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        return object : BaseInputConnection(this, false) {
            private var draft = ""

            private fun commit(text: String) {
                draft = ""
                Bridge.send("draft", "")
                if (text.isNotEmpty()) Bridge.send("text", text)
            }

            override fun commitText(text: CharSequence, cursor: Int): Boolean {
                commit(text.toString())
                return true
            }

            override fun setComposingText(text: CharSequence, cursor: Int): Boolean {
                draft = text.toString()
                Bridge.send("draft", draft)
                return true
            }

            override fun finishComposingText(): Boolean {
                if (draft.isNotEmpty()) commit(draft)
                return true
            }

            override fun deleteSurroundingText(before: Int, after: Int): Boolean {
                repeat(before) { Bridge.send("key", "backspace") }
                repeat(after) { Bridge.send("key", "delete") }
                return true
            }

            override fun performEditorAction(action: Int): Boolean {
                if (draft.isNotEmpty()) commit(draft)
                Bridge.send("key", "enter")
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) when (event.keyCode) {
                    KeyEvent.KEYCODE_DEL -> Bridge.send("key", "backspace")
                    KeyEvent.KEYCODE_FORWARD_DEL -> Bridge.send("key", "delete")
                    KeyEvent.KEYCODE_ENTER -> Bridge.send("key", "enter")
                    KeyEvent.KEYCODE_DPAD_LEFT -> Bridge.send("key", "left")
                    KeyEvent.KEYCODE_DPAD_RIGHT -> Bridge.send("key", "right")
                    else -> event.unicodeChar.takeIf { it != 0 }?.let { commit(String(Character.toChars(it))) }
                }
                return true
            }
        }
    }
}
