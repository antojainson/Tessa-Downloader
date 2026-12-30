package app.tessa.downloader

import android.content.Context
import android.content.Intent
import android.net.Uri
import com.yausername.aria2c.Aria2c
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import java.util.concurrent.locks.ReentrantReadWriteLock
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

enum class State(val label: String) {
    QUEUED("Queued"),
    ACTIVE("Downloading"),
    PAUSED("Paused"),
    DONE("Completed"),
    FAILED("Failed"),
    CANCELLED("Cancelled"),
}

/** One download, as the list shows it. */
class Item(val id: Int, val link: String, val settings: Settings) {
    @Volatile var name = link
    @Volatile var percent = 0
    @Volatile var state = State.QUEUED
    @Volatile var note = ""
    @Volatile var done = 0L
    @Volatile var total = 0L
    @Volatile var speed = ""
    @Volatile var left = -1L
    @Volatile var saved: Uri? = null
    /** When it may start, in milliseconds since 1970. */
    var notBefore = 0L
    /** Counts the runs, so a stopped one cannot change a newer one. */
    @Volatile var run = 0

    val process get() = "tessa-$id-$run"
    val finished get() = state == State.DONE || state == State.FAILED || state == State.CANCELLED

    fun folder(context: Context) = File(context.filesDir, "work/$id")
}

/** The list of downloads and their queue. */
object Downloads {
    val items = CopyOnWriteArrayList<Item>()
    /** A download has finished and the list has not been looked at since. */
    @Volatile var unseen = false
    private var lastId = 0
    private var loaded = false
    private var ready = false

    /** Unpacks yt-dlp, FFmpeg and aria2. The first time takes a little while. */
    @Synchronized
    fun prepare(context: Context) {
        if (ready) return
        // A downloader cut short while updating is dropped, so the built-in one returns.
        val downloader = File(context.noBackupFilesDir, "youtubedl-android/yt-dlp/yt-dlp")
        if (downloader.exists() && downloader.length() < 1_000_000) downloader.delete()
        YoutubeDL.getInstance().init(context.applicationContext)
        FFmpeg.getInstance().init(context.applicationContext)
        Aria2c.getInstance().init(context.applicationContext)
        ready = true
    }

    /** Held for reading while yt-dlp runs, and for writing while it is replaced. */
    val downloader = ReentrantReadWriteLock()

    /**
     * Sites change often, and the yt-dlp that comes inside the app soon stops working with some,
     * so the newest is fetched once a day. Null if it could not be replaced just now.
     */
    fun updateDownloader(context: Context): YoutubeDL.UpdateStatus? {
        prepare(context)
        // Not while a download is using it.
        if (!downloader.writeLock().tryLock()) return null
        try {
            val status = YoutubeDL.getInstance()
                .updateYoutubeDL(context.applicationContext, YoutubeDL.UpdateChannel.STABLE)
            updates(context).edit().putLong("at", System.currentTimeMillis()).apply()
            return status
        } finally {
            downloader.writeLock().unlock()
        }
    }

    private fun updates(context: Context) = context.getSharedPreferences("downloader", Context.MODE_PRIVATE)

    fun isDownloaderOld(context: Context) =
        System.currentTimeMillis() - updates(context).getLong("at", 0) > 86_400_000L

    @Synchronized
    fun load(context: Context) {
        if (loaded) return
        loaded = true
        runCatching {
            val array = JSONArray(File(context.filesDir, "history.json").readText())
            for (i in 0 until array.length()) {
                val json = array.getJSONObject(i)
                val item = Item(json.getInt("id"), json.getString("link"), Settings.from(json.getJSONObject("settings")))
                item.name = json.getString("name")
                item.percent = json.getInt("percent")
                // Whatever was running when the app was closed can be resumed.
                item.state = State.valueOf(json.getString("state"))
                    .let { if (it == State.ACTIVE || it == State.QUEUED) State.PAUSED else it }
                item.note = json.optString("note")
                item.done = json.optLong("done")
                item.total = json.optLong("total")
                item.saved = json.optString("saved").takeIf { it.isNotEmpty() }?.let(Uri::parse)
                items.add(item)
                lastId = maxOf(lastId, item.id)
            }
        }
    }

    @Synchronized
    fun save(context: Context) {
        val array = JSONArray()
        for (item in items) {
            array.put(
                JSONObject().put("id", item.id).put("link", item.link).put("settings", item.settings.json())
                    .put("name", item.name).put("percent", item.percent).put("state", item.state.name)
                    .put("note", item.note).put("done", item.done).put("total", item.total)
                    .put("saved", item.saved?.toString().orEmpty())
            )
        }
        val part = File(context.filesDir, "history.part")
        part.writeText(array.toString())
        part.renameTo(File(context.filesDir, "history.json"))
    }

    @Synchronized
    fun create(link: String, settings: Settings) = Item(++lastId, link, settings).also { items.add(0, it) }

    /** Queues a download and wakes the service that runs the queue. */
    fun start(context: Context, item: Item) {
        item.state = State.QUEUED
        item.note = ""
        save(context)
        wake(context)
    }

    fun wake(context: Context) {
        context.startForegroundService(Intent(context, DownloadService::class.java))
    }

    fun stop(context: Context, item: Item, state: State) {
        val process = item.process
        item.state = state
        item.run++
        item.speed = ""
        item.left = -1
        Thread { Engine.stop(process) }.start()
        save(context)
        if (items.any { it.state == State.QUEUED }) wake(context)
    }

    fun remove(context: Context, item: Item) {
        if (!item.finished) stop(context, item, State.CANCELLED)
        items.remove(item)
        item.folder(context).deleteRecursively()
        save(context)
    }

    /** The first web or magnet address in some text, such as what another app shares. */
    fun linkIn(text: String): String? =
        Regex("""(https?://|ftp://|magnet:\?)\S+""").find(text)?.value
}
