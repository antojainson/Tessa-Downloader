package app.tessa.downloader

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.os.IBinder
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import java.io.File
import java.util.concurrent.Executors

/** Downloads in the foreground, so Android lets it carry on when the app is left. */
class DownloadService : Service() {
    private val workers = Executors.newFixedThreadPool(2)
    private var running = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startForeground(NOTICE, notice("Downloading"))
        val item = Downloads.items.find { it.id == intent?.getIntExtra(ID, 0) }
        if (item == null) {
            stopIfIdle()
            return START_NOT_STICKY
        }
        synchronized(this) { running++ }
        workers.execute {
            try {
                download(item)
            } finally {
                synchronized(this) { running-- }
                stopIfIdle()
            }
        }
        return START_NOT_STICKY
    }

    /** Android limits how long this kind of service may run. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Downloads.items.filter { !it.done }.forEach {
            it.state = State.CANCELLED
            YoutubeDL.getInstance().destroyProcessById(it.process)
        }
        stopSelf()
    }

    private fun stopIfIdle() {
        synchronized(this) {
            if (running == 0) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
    }

    private fun download(item: Item) {
        if (item.state == State.CANCELLED) return
        // A folder of its own, so whatever appears in it belongs to this download.
        val folder = File(cacheDir, item.process)
        folder.deleteRecursively()
        folder.mkdirs()
        try {
            item.state = State.ACTIVE
            Downloads.prepare(this)
            YoutubeDL.getInstance().execute(request(item, folder), item.process) { percent, _, _ ->
                if (percent >= 0) item.percent = percent.toInt()
            }
            if (item.state == State.CANCELLED) return
            val files = folder.listFiles().orEmpty().filter { it.isFile && it.extension != "part" }
            if (files.isEmpty()) throw IllegalStateException("Nothing was downloaded")
            for (file in files) {
                item.name = file.name
                item.saved = publish(file)
            }
            item.percent = 100
            item.state = State.DONE
        } catch (error: Exception) {
            if (item.state != State.CANCELLED) {
                item.state = State.FAILED
                item.note = reason(error)
            }
        } finally {
            folder.deleteRecursively()
        }
    }

    private fun request(item: Item, folder: File) = YoutubeDLRequest(item.link).apply {
        addOption("-o", "${folder.absolutePath}/%(title).80B [%(id)s].%(ext)s")
        addOption("--no-playlist")
        addOption("--no-mtime")
        if (item.audio) {
            addOption("-x")
            addOption("--audio-format", "mp3")
        } else {
            val limit = if (item.height > 0) "[height<=${item.height}]" else ""
            addOption("-f", "bv*$limit+ba/b$limit/bv*+ba/b")
            // MP4 where there is a choice, as phones play it everywhere.
            addOption("-S", "res,ext:mp4:m4a")
            addOption("--merge-output-format", "mp4")
        }
    }

    /** Copies a finished file into Download/Tessa, where other apps can see it. */
    private fun publish(file: File): Uri {
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, file.name)
            put(MediaStore.Downloads.MIME_TYPE, type ?: "application/octet-stream")
            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/Tessa")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val target = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw IllegalStateException("Could not create the file")
        try {
            contentResolver.openOutputStream(target)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
        } catch (error: Exception) {
            contentResolver.delete(target, null, null)
            throw error
        }
        values.clear()
        values.put(MediaStore.Downloads.IS_PENDING, 0)
        contentResolver.update(target, values, null, null)
        return target
    }

    private fun reason(error: Exception): String {
        val text = error.message.orEmpty()
        val line = text.lines().lastOrNull { it.startsWith("ERROR") } ?: text.lines().lastOrNull { it.isNotBlank() }
        return line?.removePrefix("ERROR: ")?.take(200) ?: "Unknown error"
    }

    private fun notice(text: String): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW)
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_download)
            .setContentTitle("Tessa Downloader")
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .build()
    }

    companion object {
        const val ID = "id"
        private const val CHANNEL = "downloads"
        private const val NOTICE = 1
    }
}
