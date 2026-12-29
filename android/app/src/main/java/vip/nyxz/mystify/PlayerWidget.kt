package vip.nyxz.mystify

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import android.os.Build
import android.os.Bundle
import android.util.SizeF
import android.view.View
import android.widget.RemoteViews
import org.json.JSONObject
import java.io.File

/** The song and its controls on the home screen, in the layout that fits the size it is given. */
class PlayerWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        for (id in ids) manager.updateAppWidget(id, views(context, manager.getAppWidgetOptions(id)))
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        manager.updateAppWidget(id, views(context, options))
    }

    companion object {
        private const val SIDE = 360
        private var drawn: Pair<String, Bitmap>? = null

        private fun song(context: Context) = File(context.filesDir, "widget.json")
        private fun cover(context: Context) = File(context.filesDir, "widget.jpg")

        /** Shows what plays now, and keeps it for when the app is gone. */
        fun show(context: Context, song: JSONObject, picture: Bitmap?) {
            Thread {
                try {
                    synchronized(this) {
                        song(context).writeText(song.toString())
                        val art = song.optString("art")
                        if (picture != null && drawn?.first != art) {
                            cover(context).outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 90, it) }
                            drawn = art to rounded(picture)
                        }
                    }
                    refresh(context)
                } catch (e: Exception) {
                    android.util.Log.w("Mystify", "the widget could not be drawn", e)
                }
            }.start()
        }

        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            for (id in manager.getAppWidgetIds(ComponentName(context, PlayerWidget::class.java))) {
                manager.updateAppWidget(id, views(context, manager.getAppWidgetOptions(id)))
            }
        }

        private fun rounded(from: Bitmap): Bitmap {
            val size = minOf(from.width, from.height)
            val square = Bitmap.createBitmap(from, (from.width - size) / 2, (from.height - size) / 2, size, size)
            val small = Bitmap.createScaledBitmap(square, SIDE, SIDE, true)
            val out = Bitmap.createBitmap(SIDE, SIDE, Bitmap.Config.ARGB_8888)
            val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { shader = BitmapShader(small, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP) }
            Canvas(out).drawRoundRect(RectF(0f, 0f, SIDE.toFloat(), SIDE.toFloat()), SIDE * 0.09f, SIDE * 0.09f, paint)
            return out
        }

        /** The color of the cover, dark enough for white words. */
        private fun ground(picture: Bitmap?): Int {
            val tiny = Bitmap.createScaledBitmap(picture ?: return 0xFF1C1C1E.toInt(), 8, 8, true)
            var best = 0f
            val hsv = FloatArray(3)
            var color = floatArrayOf(0f, 0f, 0.14f)
            for (y in 1 until 7) for (x in 1 until 7) {
                Color.colorToHSV(tiny.getPixel(x, y), hsv)
                val strength = hsv[1] * (0.3f + hsv[2])
                if (strength > best) {
                    best = strength
                    color = hsv.clone()
                }
            }
            return Color.HSVToColor(floatArrayOf(color[0], (color[1] * 0.85f).coerceAtMost(0.75f), color[2].coerceIn(0.18f, 0.34f)))
        }

        private fun views(context: Context, options: Bundle): RemoteViews {
            val file = song(context)
            val song = try { JSONObject(file.readText()) } catch (e: Exception) { JSONObject() }
            val picture = synchronized(this) {
                drawn?.second ?: BitmapFactory.decodeFile(cover(context).path)?.let(::rounded)?.also { drawn = song.optString("art") to it }
            }
            val color = ground(picture)
            fun make(layout: Int) = fill(context, layout, song, picture, color)
            if (Build.VERSION.SDK_INT >= 31) {
                // The launcher picks the largest one that fits, also while it is being resized.
                return RemoteViews(
                    mapOf(
                        SizeF(48f, 48f) to make(R.layout.widget_small),
                        SizeF(220f, 48f) to make(R.layout.widget_wide),
                        SizeF(380f, 48f) to make(R.layout.widget_wider),
                        SizeF(240f, 92f) to make(R.layout.widget_stacked),
                        SizeF(180f, 180f) to make(R.layout.widget_large),
                    )
                )
            }
            val w = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 250)
            val h = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 60)
            return make(
                when {
                    w >= 180 && h >= 180 -> R.layout.widget_large
                    w >= 240 && h >= 92 -> R.layout.widget_stacked
                    w >= 380 -> R.layout.widget_wider
                    w >= 220 -> R.layout.widget_wide
                    else -> R.layout.widget_small
                }
            )
        }

        private fun fill(context: Context, layout: Int, song: JSONObject, picture: Bitmap?, color: Int): RemoteViews {
            val running = PlayerService.running != null
            val playing = running && song.optBoolean("playing")
            val liked = song.optBoolean("liked")
            val open = PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
            // Without a player, the app has to start before it can play.
            fun press(control: String): PendingIntent = if (running) {
                PendingIntent.getForegroundService(context, control.hashCode(), Intent(context, PlayerService::class.java).putExtra("control", control), PendingIntent.FLAG_IMMUTABLE)
            } else {
                PendingIntent.getActivity(context, 1, Intent(context, MainActivity::class.java).setAction("play").putExtra("play", true), PendingIntent.FLAG_IMMUTABLE)
            }
            return RemoteViews(context.packageName, layout).apply {
                setInt(R.id.back, "setColorFilter", color)
                if (picture != null) setImageViewBitmap(R.id.cover, picture) else setImageViewResource(R.id.cover, R.drawable.icon)
                setOnClickPendingIntent(android.R.id.background, open)
                setImageViewResource(R.id.toggle, if (playing) R.drawable.ic_pause else R.drawable.ic_play)
                setOnClickPendingIntent(R.id.toggle, press(if (playing) "pause" else "play"))
                if (layout == R.layout.widget_small) return@apply
                setTextViewText(R.id.title, song.optString("title").ifEmpty { context.getString(R.string.widget_empty) })
                setTextViewText(R.id.artist, song.optString("artist").ifEmpty { context.getString(R.string.widget_open) })
                setOnClickPendingIntent(R.id.previous, press("previous"))
                setOnClickPendingIntent(R.id.next, press("next"))
                if (layout == R.layout.widget_wide) return@apply
                // Only the app itself can change the Liked Songs.
                setViewVisibility(R.id.like, if (running && !Bridge.alone) View.VISIBLE else View.GONE)
                setImageViewResource(R.id.like, if (liked) R.drawable.ic_heart else R.drawable.ic_heart_outline)
                setOnClickPendingIntent(R.id.like, press("like"))
            }
        }
    }
}
