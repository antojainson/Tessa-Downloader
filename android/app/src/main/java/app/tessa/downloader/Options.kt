package app.tessa.downloader

import android.content.Context
import org.json.JSONObject

/** The choices the PC app offers, in the same order and words. */
object Options {
    val FORMATS = listOf("mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "opus", "flac", "wav")
    private val AUDIO = setOf("mp3", "m4a", "opus", "flac", "wav")

    fun isAudio(format: String) = format in AUDIO
    fun formatLabel(format: String) =
        "${format.uppercase()} (${Words.tr(if (isAudio(format)) "audio only" else "video")})"

    /** Height and frame rate. 0 is the best there is, or the rate as it comes. */
    val QUALITIES: List<Pair<Int, Int>> =
        listOf(0, 2160, 1440, 1080, 720).flatMap { listOf(it to 60, it to 30) } + listOf(480 to 0, 360 to 0)

    fun qualityLabel(height: Int, fps: Int): String {
        val name = when (height) {
            0 -> Words.tr("Best available")
            2160 -> "2160p (4K)"
            else -> "${height}p"
        }
        return if (fps == 0) name else "$name · $fps fps"
    }

    val AUDIO_RATES = listOf(320, 256, 192, 128, 96)
    val PARTS = listOf(1, 4, 8, 16, 32)
    fun partsLabel(parts: Int) = if (parts == 1) Words.tr("Normal") else Words.tr("{} parts", parts)

    val AT_ONCE = listOf(0, 1, 2, 3, 4, 5)
    const val MOST_AT_ONCE = 50
    fun atOnceLabel(count: Int) = when (count) {
        0 -> "No queue (all)"
        1 -> "1 file"
        else -> Words.tr("{} files", count)
    }

    val SPEEDS = listOf(0, 512, 1024, 2048, 5120, 10240)
    const val MOST_SPEED = 1_000_000
    fun speedLabel(kilobytes: Int) = when {
        kilobytes == 0 -> "No limit"
        kilobytes < 1024 -> "$kilobytes KB/s"
        else -> "${kilobytes / 1024} MB/s"
    }

    val LOGINS = listOf("None", "cookies.txt file")
}

/** What one download was asked for with, and what the Settings page holds. */
data class Settings(
    var format: String = "mp4",
    var height: Int = 0,
    var fps: Int = 60,
    var audioKbps: Int = 192,
    var parts: Int = 16,
    var speed: Int = 0,
    var atOnce: Int = 0,
    var subtitles: Boolean = false,
    var chapters: Boolean = false,
    var sponsors: Boolean = false,
    var login: String = "None",
    /** A folder the user picked. Empty means Download/Tessa. */
    var folder: String = "",
    var playlist: Boolean = false,
    var clipStart: String = "",
    var clipEnd: String = "",
    /** A code such as "ta", or empty to follow the phone. */
    var language: String = "",
) {
    fun json(): JSONObject = JSONObject()
        .put("format", format).put("height", height).put("fps", fps).put("audioKbps", audioKbps)
        .put("split", parts).put("speed", speed).put("atOnce", atOnce).put("subtitles", subtitles)
        .put("chapters", chapters).put("sponsors", sponsors).put("login", login).put("folder", folder)
        .put("playlist", playlist).put("clipStart", clipStart).put("clipEnd", clipEnd).put("language", language)

    /** Keeps these as the choices for next time. A clip and "everything" are for one link only. */
    fun save(context: Context) {
        val kept = copy(playlist = false, clipStart = "", clipEnd = "")
        context.getSharedPreferences("settings", Context.MODE_PRIVATE).edit()
            .putString("json", kept.json().toString()).apply()
    }

    companion object {
        fun from(json: JSONObject) = Settings(
            json.optString("format", "mp4"), json.optInt("height"), json.optInt("fps", 60),
            json.optInt("audioKbps", 192), json.optInt("split", 16), json.optInt("speed"),
            json.optInt("atOnce"), json.optBoolean("subtitles"), json.optBoolean("chapters"),
            json.optBoolean("sponsors"), json.optString("login", "None"), json.optString("folder"),
            json.optBoolean("playlist"), json.optString("clipStart"), json.optString("clipEnd"), json.optString("language"),
        )

        fun load(context: Context): Settings {
            val saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE).getString("json", null)
            return runCatching { from(JSONObject(saved!!)) }.getOrDefault(Settings())
        }
    }
}

/** "90", "1:30" or "1:02:03" in seconds. Null if empty, an error if it is not a time. */
fun parseTime(text: String): Double? {
    if (text.isBlank()) return null
    val parts = text.trim().split(':')
    require(parts.size <= 3) { "'$text' is not a time" }
    return parts.fold(0.0) { total, part ->
        total * 60 + requireNotNull(part.toDoubleOrNull()?.takeIf { it >= 0 }) { "'$text' is not a time" }
    }
}

/**
 * Whether the file is a cookies.txt: text with seven tab-separated fields to a cookie. yt-dlp
 * fails every download when it is given anything else, such as a picture.
 */
fun isCookies(file: java.io.File): Boolean = file.isFile && file.length() < (5 shl 20) && runCatching {
    Charsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(file.readBytes())).lines()
        .any { it.split('\t').size == 7 }
}.getOrDefault(false)
