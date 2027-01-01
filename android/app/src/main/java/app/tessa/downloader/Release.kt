package app.tessa.downloader

import android.content.Context
import android.os.Build
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/** Whether GitHub has a newer release of the app than this one. */
object Release {
    private const val REPOSITORY = "antojainson/Tessa-Downloader"

    /** The newest release's version if later than this app's, else null, also when offline. */
    fun newer(context: Context): String? = runCatching {
        val link = URL("https://api.github.com/repos/$REPOSITORY/releases/latest")
        val connection = link.openConnection() as HttpURLConnection
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        val text = connection.inputStream.bufferedReader().use { it.readText() }
        val found = JSONObject(text).getString("tag_name").removePrefix("v")
        val have = context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: return null
        found.takeIf { isNewer(it, have) }
    }.getOrNull()

    /** Compared number by number, so 1.10 is later than 1.9. */
    private fun isNewer(found: String, have: String): Boolean {
        val a = found.split('.').map { it.toIntOrNull() ?: 0 }
        val b = have.split('.').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(a.size, b.size)) {
            val difference = a.getOrElse(i) { 0 } - b.getOrElse(i) { 0 }
            if (difference != 0) return difference > 0
        }
        return false
    }

    /** This phone's APK on the newest release. */
    fun file(): String {
        val kind = if (Build.SUPPORTED_64_BIT_ABIS.isEmpty()) "-32bit" else ""
        return "https://github.com/$REPOSITORY/releases/latest/download/Tessa-Downloader-android$kind.apk"
    }
}
