package vip.nyxz.mystify

import android.Manifest
import android.app.NativeActivity
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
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
        val MUSIC = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE
    }

    override fun onCreate(state: Bundle?) {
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

    override fun onStart() {
        super.onStart()
        seen = true
    }

    override fun onResume() {
        super.onResume()
        val apk = waiting ?: return
        waiting = null
        if (packageManager.canRequestPackageInstalls()) install(apk) else Bridge.send("install_failed", "permission")
    }

    override fun onStop() {
        seen = false
        super.onStop()
    }

    override fun onDestroy() {
        Bridge.activity = null
        PlayerService.running?.end()
        super.onDestroy()
        // The program holds on to the activity it began with, and cannot go on in another.
        if (isFinishing) android.os.Process.killProcess(android.os.Process.myPid())
    }

    @Suppress("DEPRECATION")
    private fun tellInsets(insets: WindowInsets) {
        val (top, bottom, keyboard) = if (Build.VERSION.SDK_INT >= 30) {
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            Triple(bars.top, bars.bottom, insets.getInsets(WindowInsets.Type.ime()).bottom)
        } else {
            Triple(insets.systemWindowInsetTop, insets.stableInsetBottom, insets.systemWindowInsetBottom)
        }
        Bridge.send("insets", JSONArray(listOf(top, bottom, keyboard)))
    }

    fun handle(m: JSONObject) {
        when {
            m.has("keyboard") -> keys.show(m.getBoolean("keyboard"))
            m.has("copy") -> clipboard().setPrimaryClip(ClipData.newPlainText("Mystify", m.getString("copy")))
            m.has("paste") -> clipboard().primaryClip?.getItemAt(0)?.coerceToText(this)?.let { Bridge.send("pasted", it.toString()) }
            m.has("open") -> startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(m.getString("open"))))
            m.has("leave") -> moveTaskToBack(true)
            m.has("music") -> if (checkSelfPermission(MUSIC) == PackageManager.PERMISSION_GRANTED) Bridge.send("music") else requestPermissions(arrayOf(MUSIC), 2)
            m.has("install") -> install(File(m.getString("install")))
        }
    }

    override fun onRequestPermissionsResult(code: Int, names: Array<String>, results: IntArray) {
        if (code == 2) Bridge.send("music", results.firstOrNull() == PackageManager.PERMISSION_GRANTED)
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
