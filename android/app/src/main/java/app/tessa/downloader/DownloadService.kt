package app.tessa.downloader

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import app.tessa.downloader.Words.tr

/** Runs the queue in the foreground, so Android lets downloads carry on when the app is left. */
class DownloadService : Service() {
    private val handler = Handler(Looper.getMainLooper())
    private var running = 0

    private val tick = object : Runnable {
        override fun run() {
            handler.removeCallbacks(this)
            pump()
            val waiting = Downloads.items.any { it.state == State.QUEUED }
            if (running == 0 && !waiting) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            } else {
                handler.postDelayed(this, 1000)
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Words.load(this, Settings.load(this).language)
        startForeground(NOTICE, notice())
        Downloads.load(this)
        tick.run()
        return START_NOT_STICKY
    }

    /** Starts as many waiting downloads as may run together. */
    private fun pump() {
        val limit = Settings.load(this).atOnce
        val now = System.currentTimeMillis()
        // Oldest first.
        for (item in Downloads.items.sortedBy { it.id }) {
            if (limit > 0 && running >= limit) return
            if (item.state != State.QUEUED || item.notBefore > now) continue
            item.state = State.ACTIVE
            item.run++
            running++
            val run = item.run
            Thread {
                work(item, run)
                handler.post {
                    running--
                    tick.run()
                }
            }.start()
        }
    }

    private fun work(item: Item, run: Int) {
        try {
            val files = Engine.download(this, item)
            if (item.run != run) return
            if (files.isEmpty()) throw IllegalStateException("Nothing was downloaded")
            item.speed = "Saving…"
            var first = true
            for (file in files) {
                // Every file after the first gets its own line, as on the PC.
                val entry = if (first) item else Downloads.create(item.link, item.settings)
                entry.name = file.name
                entry.total = file.length()
                entry.done = entry.total
                entry.saved = Engine.publish(this, item, file)
                entry.percent = 100
                entry.state = State.DONE
                first = false
            }
            item.speed = ""
            item.left = -1
            item.folder(this).deleteRecursively()
            Downloads.unseen = true
        } catch (error: Exception) {
            if (item.run == run) {
                item.state = State.FAILED
                item.speed = ""
                item.note = reason(error)
            }
        }
        Downloads.save(this)
    }

    private fun reason(error: Exception): String {
        val text = error.message.orEmpty()
        val line = text.lines().lastOrNull { it.startsWith("ERROR") } ?: text.lines().lastOrNull { it.isNotBlank() }
        return line?.removePrefix("ERROR: ")?.take(200) ?: "Unknown error"
    }

    /** Android limits how long this kind of service may run. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Downloads.items.filter { it.state == State.ACTIVE || it.state == State.QUEUED }
            .forEach { Downloads.stop(this, it, State.PAUSED) }
        stopSelf()
    }

    private fun notice(): Notification {
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, tr("Downloads"), NotificationManager.IMPORTANCE_LOW)
        )
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_download)
            .setContentTitle("Tessa Downloader")
            .setContentText(tr("Downloading"))
            .setContentIntent(open)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val CHANNEL = "downloads"
        private const val NOTICE = 1
    }
}
