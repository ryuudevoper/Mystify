package vip.nyxz.mystify

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.media.MediaDescription
import android.media.browse.MediaBrowser.MediaItem
import android.net.Uri
import android.os.Binder
import android.os.Bundle
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.Process
import android.service.media.MediaBrowserService
import org.json.JSONObject
import java.io.File
import java.net.URL
import java.security.MessageDigest

/** The library on the screen of a car. The program itself has to run on the phone for it to play. */
class CarService : MediaBrowserService() {
    companion object {
        /** Whether a car shows it right now. */
        var shown = false
            private set
        private var running: CarService? = null
        private const val ROOT = "root"

        private fun file(context: Context) = File(context.filesDir, "shelf.json")

        /** Takes what the program says is in the library. */
        fun fill(context: Context, shelf: JSONObject) {
            file(context).writeText(shelf.toString())
            running?.notifyChildrenChanged(ROOT)
        }

        /** The library has names that are nobody else's business. */
        private val GUESTS = setOf("com.google.android.projection.gearhead", "com.google.android.googlequicksearchbox", "com.android.systemui", "com.android.bluetooth")
    }

    override fun onCreate() {
        super.onCreate()
        running = this
        sessionToken = Deck.session(this).sessionToken
    }

    override fun onBind(intent: Intent?): IBinder? {
        shown = true
        return super.onBind(intent)
    }

    override fun onUnbind(intent: Intent?): Boolean {
        shown = false
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        running = null
        shown = false
        super.onDestroy()
    }

    override fun onGetRoot(guest: String, uid: Int, hints: Bundle?): BrowserRoot? {
        // The name alone could be made up.
        val real = packageManager.getPackagesForUid(uid)?.contains(guest) == true
        val known = uid == Process.myUid() || uid == Process.SYSTEM_UID || real && guest in GUESTS
        return if (known) BrowserRoot(ROOT, null) else null
    }

    override fun onLoadChildren(parent: String, result: Result<MutableList<MediaItem>>) {
        val shelf = try { JSONObject(file(this).readText()) } catch (e: Exception) { JSONObject() }
        val all = mutableListOf<MediaItem>()
        fun item(id: String, name: String, by: String, art: String, kind: Int) = all.add(
            MediaItem(MediaDescription.Builder().setMediaId(id).setTitle(name).setSubtitle(by).setIconUri(CarArt.of(art)).build(), kind)
        )
        val runs = Bridge.activity != null || Bridge.alone || PlayerService.running != null
        val groups = shelf.optJSONArray("groups")
        if (!runs || groups == null) {
            val say = shelf.optString("closed").ifEmpty { "Open Mystify on your phone" }
            if (parent == ROOT) item("closed", say, "", "", MediaItem.FLAG_BROWSABLE)
            return result.sendResult(all)
        }
        for (n in 0 until groups.length()) {
            val group = groups.getJSONObject(n)
            val items = group.getJSONArray("items")
            if (parent == ROOT) {
                if (items.length() > 0) item(group.getString("id"), group.getString("name"), "", "", MediaItem.FLAG_BROWSABLE)
            } else if (parent == group.getString("id")) {
                for (i in 0 until items.length()) items.getJSONObject(i).let { item(it.getString("uri"), it.getString("name"), it.optString("by"), it.optString("art"), MediaItem.FLAG_PLAYABLE) }
            }
        }
        result.sendResult(all)
    }
}

/** Covers for the car, which only takes pictures from the phone itself. */
class CarArt : ContentProvider() {
    companion object {
        private const val NAME = "vip.nyxz.mystify.art"
        private fun fine(url: String) = Uri.parse(url).let { it.scheme == "https" && (it.host?.endsWith(".scdn.co") == true || it.host?.endsWith(".spotifycdn.com") == true) }
        fun of(url: String): Uri? = if (fine(url)) Uri.Builder().scheme("content").authority(NAME).appendPath(url).build() else null
    }

    override fun onCreate() = true

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor? {
        val url = uri.lastPathSegment?.takeIf(::fine) ?: return null
        if (mode != "r") return null
        val folder = File(context!!.cacheDir, "car").apply { mkdirs() }
        val name = MessageDigest.getInstance("SHA-256").digest(url.toByteArray()).joinToString("") { "%02x".format(it) }
        val file = File(folder, name)
        val token = Binder.clearCallingIdentity()
        try {
            if (!file.isFile) {
                folder.listFiles()?.takeIf { it.size > 300 }?.sortedBy { it.lastModified() }?.take(100)?.forEach { it.delete() }
                val part = File.createTempFile("art", null, folder)
                URL(url).openConnection().apply { connectTimeout = 8000; readTimeout = 8000 }.getInputStream().use { from -> part.outputStream().use { from.copyTo(it) } }
                part.renameTo(file)
            }
            return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        } finally {
            Binder.restoreCallingIdentity(token)
        }
    }

    override fun getType(uri: Uri) = "image/jpeg"
    override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, sort: String?) = null
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, selection: String?, args: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?) = 0
}
