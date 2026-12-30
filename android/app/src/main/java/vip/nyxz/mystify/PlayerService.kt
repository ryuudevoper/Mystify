package vip.nyxz.mystify

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.VolumeProvider
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.view.KeyEvent
import org.json.JSONObject
import java.net.URL

/** Keeps the music going while the app is not seen, with its controls in the notifications and on the lock screen. */
class PlayerService : Service() {
    companion object {
        var running: PlayerService? = null
            private set
        var song: JSONObject? = null

        /** Whether the music outlives the app when that is swiped away. */
        fun goesOn(): Boolean {
            val s = song ?: return false
            return running != null && s.optBoolean("playing") && !s.optBoolean("stops") && s.isNull("away")
        }

        private const val CHANNEL = "player"
        private const val NOTE = 1

        /** The keys on headphones. What they do is decided in `headset.rs`. */
        private val BUTTONS = setOf(
            KeyEvent.KEYCODE_HEADSETHOOK, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PAUSE,
            KeyEvent.KEYCODE_MEDIA_STOP, KeyEvent.KEYCODE_MEDIA_NEXT, KeyEvent.KEYCODE_MEDIA_PREVIOUS
        )
    }

    private lateinit var session: MediaSession
    private lateinit var awake: PowerManager.WakeLock
    private lateinit var clicked: PowerManager.WakeLock
    private lateinit var focus: AudioFocusRequest
    private var focused = false
    private var paused = false
    private var cover: Pair<String, Bitmap>? = null
    private var fetching = ""

    /** Headphones that are pulled out must not leave the phone playing aloud. */
    private val noisy = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = Bridge.send("control", "hush")
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        running = this
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Mystify", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
        )
        awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mystify:player")
        clicked = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mystify:click").apply { setReferenceCounted(false) }
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setOnAudioFocusChangeListener { change ->
                when (change) {
                    AudioManager.AUDIOFOCUS_LOSS -> {
                        focused = false
                        paused = false
                        Bridge.send("control", "hush")
                    }
                    AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                        paused = song?.optBoolean("playing") == true && !away()
                        Bridge.send("control", "hush")
                    }
                    AudioManager.AUDIOFOCUS_GAIN -> if (paused) {
                        paused = false
                        Bridge.send("control", "play")
                    }
                }
            }.build()
        session = MediaSession(this, "Mystify").apply {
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
            })
            isActive = true
        }
        registerReceiver(noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        show()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        val control = intent?.getStringExtra("control")
        if (control == "gone") {
            // The notification was swiped away. Without a window, nothing would bring it back.
            if (Bridge.alone) {
                end()
                android.os.Process.killProcess(android.os.Process.myPid())
            }
            return START_NOT_STICKY
        }
        control?.let { Bridge.send("control", it) }
        show()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        running = null
        unregisterReceiver(noisy)
        getSystemService(AudioManager::class.java).abandonAudioFocusRequest(focus)
        if (awake.isHeld) awake.release()
        session.release()
        // Its buttons start the app from here on.
        PlayerWidget.refresh(applicationContext)
        super.onDestroy()
    }

    /** Another device plays, and this one only shows and controls it. */
    private fun away() = song?.isNull("away") == false

    private var volume: VolumeProvider? = null

    /** Lets the keys on the side of the phone change the volume of the device that plays. */
    private fun routeVolume() {
        val level = if (away()) song?.optInt("away") ?: 0 else null
        val known = volume
        if (level == null) {
            if (known != null) session.setPlaybackToLocal(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
            volume = null
        } else if (known != null) {
            if (known.currentVolume != level) known.currentVolume = level
        } else {
            volume = object : VolumeProvider(VOLUME_CONTROL_ABSOLUTE, 100, level) {
                override fun onSetVolumeTo(to: Int) {
                    currentVolume = to.coerceIn(0, 100)
                    Bridge.send("volume", currentVolume)
                }

                override fun onAdjustVolume(direction: Int) = onSetVolumeTo(currentVolume + direction * 4)
            }.also(session::setPlaybackToRemote)
        }
    }

    fun end() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    fun show() {
        val s = song ?: JSONObject()
        val playing = s.optBoolean("playing")
        routeVolume()
        val here = playing && !away()
        if (here && !focused) {
            focused = getSystemService(AudioManager::class.java).requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        }
        if (here && !awake.isHeld) awake.acquire(6 * 60 * 60 * 1000L) else if (!here && awake.isHeld) awake.release()
        val art = s.optString("art")
        val picture = cover?.takeIf { it.first == art }?.second
        if (picture == null && art.startsWith("https://") && art != fetching) fetch(art)
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, s.optString("title"))
                .putString(MediaMetadata.METADATA_KEY_ARTIST, s.optString("artist"))
                .putString(MediaMetadata.METADATA_KEY_ALBUM, s.optString("album"))
                .putLong(MediaMetadata.METADATA_KEY_DURATION, s.optLong("duration"))
                .apply { picture?.let { putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) } }
                .build()
        )
        // Only the app itself can change the Liked Songs.
        val heart = if (Bridge.alone) null else if (s.optBoolean("liked")) R.drawable.ic_heart else R.drawable.ic_heart_outline
        val like = s.optString("like").ifEmpty { "Like" }
        session.setPlaybackState(
            PlaybackState.Builder()
                .apply { heart?.let { addCustomAction(PlaybackState.CustomAction.Builder("like", like, it).build()) } }
                .setActions(
                    PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
                        PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SEEK_TO
                )
                .setState(if (playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED, s.optLong("position"), 1f)
                .build()
        )
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        fun button(icon: Int, name: String, control: String) = Notification.Action.Builder(
            android.graphics.drawable.Icon.createWithResource(this, icon), name,
            PendingIntent.getService(this, control.hashCode(), Intent(this, PlayerService::class.java).putExtra("control", control), PendingIntent.FLAG_IMMUTABLE)
        ).build()
        val note = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_note)
            .setContentTitle(s.optString("title", "Mystify"))
            .setContentText(s.optString("artist"))
            .setLargeIcon(picture)
            .setContentIntent(open)
            .setOngoing(playing)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(button(android.R.drawable.ic_media_previous, "<<", "previous"))
            .addAction(if (playing) button(android.R.drawable.ic_media_pause, "||", "pause") else button(android.R.drawable.ic_media_play, ">", "play"))
            .addAction(button(android.R.drawable.ic_media_next, ">>", "next"))
            .apply { heart?.let { addAction(button(it, like, "like")) } }
            .setDeleteIntent(PendingIntent.getService(this, 2, Intent(this, PlayerService::class.java).putExtra("control", "gone"), PendingIntent.FLAG_IMMUTABLE))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
            .build()
        startForeground(NOTE, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        PlayerWidget.show(applicationContext, s, picture)
    }

    private fun fetch(url: String) {
        fetching = url
        Thread {
            val picture = try {
                URL(url).openStream().use(BitmapFactory::decodeStream)
            } catch (e: Exception) {
                null
            }
            Handler(Looper.getMainLooper()).post {
                fetching = ""
                if (picture != null) {
                    cover = url to picture
                    if (running === this && song?.optString("art") == url) show()
                }
            }
        }.start()
    }
}
