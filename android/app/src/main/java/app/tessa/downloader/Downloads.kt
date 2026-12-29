package app.tessa.downloader

import android.content.Context
import android.net.Uri
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import java.util.concurrent.CopyOnWriteArrayList

/** One download, as the screen shows it. */
class Item(val id: Int, val link: String, val audio: Boolean, val height: Int) {
    @Volatile var name = link
    @Volatile var percent = 0
    @Volatile var state = State.WAITING
    @Volatile var note = ""
    @Volatile var saved: Uri? = null

    val process get() = "tessa-$id"
    val done get() = state == State.DONE || state == State.FAILED || state == State.CANCELLED
}

enum class State(val label: String) {
    WAITING("Waiting"),
    ACTIVE("Downloading"),
    DONE("Saved in Download/Tessa"),
    FAILED("Failed"),
    CANCELLED("Cancelled"),
}

/** The downloads since the app was started. The service writes them and the screen reads them. */
object Downloads {
    val items = CopyOnWriteArrayList<Item>()
    private var lastId = 0
    private var ready = false

    @Synchronized
    fun add(link: String, audio: Boolean, height: Int) =
        Item(++lastId, link, audio, height).also { items.add(0, it) }

    /** Unpacks yt-dlp and FFmpeg. The first time takes a little while. */
    @Synchronized
    fun prepare(context: Context) {
        if (ready) return
        YoutubeDL.getInstance().init(context.applicationContext)
        FFmpeg.getInstance().init(context.applicationContext)
        ready = true
    }

    /** The first web address in some text, such as what another app shares. */
    fun linkIn(text: String): String? = Regex("""https?://\S+""").find(text)?.value
}
