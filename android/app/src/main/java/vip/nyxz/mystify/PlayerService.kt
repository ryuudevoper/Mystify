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
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import org.json.JSONObject
import java.net.URL

/** Keeps the music going while the app is not seen, with its controls in the notifications and on the lock screen. */
class PlayerService : Service() {
    companion object {
        var running: PlayerService? = null
            private set
        var song: JSONObject? = null
        private const val CHANNEL = "player"
        private const val NOTE = 1
    }

    private lateinit var session: MediaSession
    private lateinit var awake: PowerManager.WakeLock
    private lateinit var focus: AudioFocusRequest
    private var focused = false
    private var paused = false
    private var cover: Pair<String, Bitmap>? = null
    private var fetching = ""

    /** Headphones that are pulled out must not leave the phone playing aloud. */
    private val noisy = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = Bridge.send("control", "pause")
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        running = this
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Mystify", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
        )
        awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mystify:player")
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setOnAudioFocusChangeListener { change ->
                when (change) {
                    AudioManager.AUDIOFOCUS_LOSS -> {
                        focused = false
                        paused = false
                        Bridge.send("control", "pause")
                    }
                    AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                        paused = song?.optBoolean("playing") == true
                        Bridge.send("control", "pause")
                    }
                    AudioManager.AUDIOFOCUS_GAIN -> if (paused) {
                        paused = false
                        Bridge.send("control", "play")
                    }
                }
            }.build()
        session = MediaSession(this, "Mystify").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = Bridge.send("control", "play")
                override fun onPause() = Bridge.send("control", "pause")
                override fun onStop() = Bridge.send("control", "pause")
                override fun onSkipToNext() = Bridge.send("control", "next")
                override fun onSkipToPrevious() = Bridge.send("control", "previous")
                override fun onSeekTo(position: Long) = Bridge.send("seek", position)
            })
            isActive = true
        }
        registerReceiver(noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        show()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        intent?.getStringExtra("control")?.let { Bridge.send("control", it) }
        show()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        running = null
        unregisterReceiver(noisy)
        getSystemService(AudioManager::class.java).abandonAudioFocusRequest(focus)
        if (awake.isHeld) awake.release()
        session.release()
        super.onDestroy()
    }

    fun end() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    fun show() {
        val s = song ?: JSONObject()
        val playing = s.optBoolean("playing")
        if (playing && !focused) {
            focused = getSystemService(AudioManager::class.java).requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        }
        if (playing && !awake.isHeld) awake.acquire(6 * 60 * 60 * 1000L) else if (!playing && awake.isHeld) awake.release()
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
        session.setPlaybackState(
            PlaybackState.Builder()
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
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
            .build()
        startForeground(NOTE, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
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
