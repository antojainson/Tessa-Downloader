package app.tessa.downloader

import java.net.HttpURLConnection
import java.net.URL

/** Finds the video addresses written in a web page, as the PC app does. */
object PageVideos {
    /** [referer] is where the links were found, which some servers ask to be told. */
    data class Page(val links: List<String>, val title: String, val referer: String)

    private val ENDINGS = listOf(".mp4", ".m4v", ".webm", ".mov", ".mkv", ".m3u8", ".mpd")
    private const val LARGEST = 5 shl 20
    private const val MOST = 100
    private const val PLAYERS = 5

    /** The videos on [address], or in a player set into it. */
    fun on(address: String, open: (String) -> HttpURLConnection): Page {
        val (html, at) = read(address, open) ?: return Page(listOf(), "", address)
        val title = title(html)
        val links = links(html, at)
        if (links.isNotEmpty()) return Page(links, title, at)
        for (frame in tags(html, "iframe").mapNotNull { attribute(it, "src") ?: attribute(it, "data-src") }
            .mapNotNull { join(at, it) }.take(PLAYERS)) {
            val (inner, innerAt) = read(frame, open) ?: continue
            val found = links(inner, innerAt)
            if (found.isNotEmpty()) return Page(found, title, innerAt)
        }
        return Page(listOf(), title, at)
    }

    private fun read(address: String, open: (String) -> HttpURLConnection): Pair<String, String>? = runCatching {
        val connection = open(address)
        if (connection.contentType?.contains("html") != true) return null
        val out = java.io.ByteArrayOutputStream()
        connection.inputStream.use { input ->
            val buffer = ByteArray(8192)
            while (out.size() < LARGEST) {
                val count = input.read(buffer)
                if (count < 0) break
                out.write(buffer, 0, count)
            }
        }
        out.toString("UTF-8") to connection.url.toString()
    }.getOrNull()

    /** Undoes the escaping that hides addresses inside scripts and attributes. */
    private fun unescaped(text: String) = text.replace("\\/", "/").replace("\\u002F", "/", ignoreCase = true)
        .replace("\\u0026", "&").replace("&quot;", "\"").replace("&#34;", "\"").replace("&amp;", "&")

    private fun tags(html: String, name: String) =
        Regex("<$name\\b[^>]*>", RegexOption.IGNORE_CASE).findAll(html).map { it.value }.toList()

    private fun attribute(tag: String, name: String) =
        Regex("\\s$name\\s*=\\s*(?:\"([^\"]*)\"|'([^']*)'|([^\\s>]+))", RegexOption.IGNORE_CASE).find(tag)
            ?.let { match -> match.groupValues.drop(1).firstOrNull { it.isNotEmpty() } }

    private fun join(base: String, link: String): String? = runCatching {
        URL(URL(base), link.trim()).toString().takeIf { it.startsWith("http://") || it.startsWith("https://") }
    }.getOrNull()

    private fun path(link: String) = link.substringBefore('?').substringBefore('#').lowercase()

    private fun isVideo(link: String) = ENDINGS.any { path(link).endsWith(it) }

    /** What the page's tags play, then any other address mentioned in it. */
    fun links(page: String, base: String): List<String> {
        val html = unescaped(page)
        val found = LinkedHashSet<String>()
        fun add(link: String?, mustEnd: Boolean) {
            val full = join(base, link ?: return) ?: return
            if (!mustEnd || isVideo(full)) found.add(full)
        }
        for (name in listOf("video", "source")) {
            for (tag in tags(html, name)) add(attribute(tag, "src") ?: attribute(tag, "data-src"), false)
        }
        for (tag in tags(html, "meta")) {
            val content = attribute(tag, "content")
            when (attribute(tag, "property") ?: attribute(tag, "name")) {
                "twitter:player:stream" -> add(content, false)
                "og:video", "og:video:url", "og:video:secure_url" -> add(content, true)
            }
        }
        val words = html.split(Regex("[\\s\"'`<>(),]+")).filter {
            it.startsWith("http://") || it.startsWith("https://") || it.startsWith("/")
        }
        // Streams first, as they hold every quality.
        val (streams, files) = words.partition { path(it).endsWith(".m3u8") || path(it).endsWith(".mpd") }
        for (word in streams + files) add(word, true)
        return found.take(MOST)
    }

    private fun title(html: String): String {
        val named = tags(html, "meta").firstOrNull { attribute(it, "property") == "og:title" }
            ?.let { attribute(it, "content") }
        val title = named ?: Regex("<title[^>]*>([^<]*)</title", RegexOption.IGNORE_CASE).find(html)
            ?.groupValues?.get(1).orEmpty()
        return unescaped(title).replace("&#39;", "'").split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    }
}
