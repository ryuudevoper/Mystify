package vip.nyxz.mystify

import android.content.Context
import android.content.Intent
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.PowerManager
import android.view.KeyEvent

/** What the notification, headphones and the car control. There is one as long as this process lives. */
object Deck {
    /** The keys on headphones. What they do is decided in `headset.rs`. */
    private val BUTTONS = setOf(
        KeyEvent.KEYCODE_HEADSETHOOK, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PAUSE,
        KeyEvent.KEYCODE_MEDIA_STOP, KeyEvent.KEYCODE_MEDIA_NEXT, KeyEvent.KEYCODE_MEDIA_PREVIOUS
    )
    const val ACTIONS = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
        PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SEEK_TO or
        PlaybackState.ACTION_PLAY_FROM_MEDIA_ID or PlaybackState.ACTION_PLAY_FROM_SEARCH

    private var session: MediaSession? = null

    fun session(context: Context): MediaSession = session ?: make(context.applicationContext).also { session = it }

    private fun make(context: Context): MediaSession {
        val clicked = context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mystify:click").apply { setReferenceCounted(false) }
        return MediaSession(context, "Mystify").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onMediaButtonEvent(intent: Intent): Boolean {
                    @Suppress("DEPRECATION")
                    val key = intent.getParcelableExtra<KeyEvent>(Intent.EXTRA_KEY_EVENT)
                    if (key == null || key.keyCode !in BUTTONS) return super.onMediaButtonEvent(intent)
                    if (key.action == KeyEvent.ACTION_DOWN && key.repeatCount == 0) {
                        // Another click may follow, and the phone must not fall asleep over it.
                        clicked.acquire(1500)
                        Bridge.send("headset", key.keyCode)
                    }
                    return true
                }

                override fun onPlay() = Bridge.send("control", "play")
                override fun onPause() = Bridge.send("control", "pause")
                override fun onStop() = Bridge.send("control", "pause")
                override fun onSkipToNext() = Bridge.send("control", "next")
                override fun onSkipToPrevious() = Bridge.send("control", "previous")
                override fun onCustomAction(action: String, extras: Bundle?) = Bridge.send("control", action)
                override fun onSeekTo(position: Long) = Bridge.send("seek", position)
                override fun onPlayFromMediaId(id: String, extras: Bundle?) = Bridge.send("play_uri", id)

                /** "Play something" comes without words. */
                override fun onPlayFromSearch(query: String?, extras: Bundle?) =
                    if (query.isNullOrBlank()) Bridge.send("control", "play") else Bridge.send("play_search", query)
            })
            setPlaybackState(PlaybackState.Builder().setActions(ACTIONS).setState(PlaybackState.STATE_NONE, 0, 1f).build())
        }
    }
}
