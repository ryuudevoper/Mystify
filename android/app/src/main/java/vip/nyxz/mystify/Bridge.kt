package vip.nyxz.mystify

import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import org.json.JSONObject

/** Everything that the Rust program and Android tell each other. Both sides send small JSON objects. */
object Bridge {
    init {
        System.loadLibrary("mystify_android")
    }

    /** Waits for what the program wants next. */
    @JvmStatic
    private external fun next(): String?

    @JvmStatic
    private external fun tell(message: String)

    /** How the phone is tilted, which comes too often for a message each time. */
    @JvmStatic
    external fun tilt(x: Float, y: Float)

    private val main = Handler(Looper.getMainLooper())
    var activity: MainActivity? = null
    private var listening = false

    /** The music goes on in this process, and the program in it cannot open a window again. */
    var alone = false

    fun send(kind: String, value: Any = true) = tell(JSONObject().put(kind, value).toString())

    fun listen() {
        if (listening) return
        listening = true
        Thread({
            while (true) {
                val text = next() ?: break
                main.post {
                    try {
                        handle(JSONObject(text))
                    } catch (e: Exception) {
                        Log.w("Mystify", "a request failed", e)
                    }
                }
            }
        }, "bridge").start()
    }

    private fun handle(m: JSONObject) {
        if (m.has("song")) {
            val at = activity ?: PlayerService.running ?: return
            PlayerService.song = m.getJSONObject("song")
            val running = PlayerService.running
            when {
                running != null -> running.show()
                // Android only lets a service start while the app is seen, or what plays was asked for in a car.
                PlayerService.song?.optBoolean("playing") == true && (activity?.seen == true || CarService.shown) ->
                    at.startForegroundService(Intent(at, PlayerService::class.java))
            }
            return
        }
        if (m.has("shelf")) {
            (activity ?: PlayerService.running)?.let { CarService.fill(it, m.getJSONObject("shelf")) }
            return
        }
        if (m.has("quit")) {
            PlayerService.running?.end()
            if (alone && activity == null) android.os.Process.killProcess(android.os.Process.myPid())
            return
        }
        activity?.handle(m)
    }
}
