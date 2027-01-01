package app.tessa.downloader

import android.content.ContentValues
import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ConcurrentHashMap

/** Runs one download with yt-dlp or aria2, the way the PC app does. */
object Engine {
    private val programs = ConcurrentHashMap<String, Process>()
    private val FILE_ENDINGS = setOf(
        "zip", "rar", "7z", "gz", "xz", "tar", "exe", "msi", "apk", "iso", "img", "dmg", "deb", "bin",
        "pdf", "epub", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "csv",
        "mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "flac", "wav", "ogg",
        "jpg", "jpeg", "png", "gif", "webp",
    )
    private val PICTURE_ENDINGS = setOf("jpg", "jpeg", "png", "gif", "webp", "bmp")

    private fun ending(link: String) =
        Uri.parse(link).path.orEmpty().substringAfterLast('/').substringAfterLast('.', "").lowercase()

    fun isTorrent(link: String) = link.startsWith("magnet:") || ending(link) == "torrent" || link.startsWith("file:")
    fun isFile(link: String) = link.startsWith("ftp://") || ending(link) in FILE_ENDINGS
    fun hasPictureName(link: String) = ending(link) in PICTURE_ENDINGS
    private fun isInstagramPost(link: String) = "instagram.com/p/" in link

    fun stop(process: String) {
        YoutubeDL.getInstance().destroyProcessById(process)
        programs.remove(process)?.destroy()
    }

    /** Downloads into the item's own folder. Returns the files that are ready. */
    fun download(context: Context, item: Item): List<File> {
        Downloads.prepare(context)
        val folder = item.folder(context).apply { mkdirs() }
        val link = item.link
        when {
            isTorrent(link) -> torrent(context, item, folder)
            "youtube.com/post/" in link -> youtubePost(context, item, folder)
            isInstagramPost(link) -> {
                // Pictures first. A post with no pictures is a video.
                runCatching { run(context, item, photoRequest(context, item, folder)) }
                if (ready(folder).isEmpty()) video(context, item, folder)
            }
            hasPictureName(link) || isFile(link) -> aria2(context, item, folder, listOf(link))
            else -> try {
                video(context, item, folder)
            } catch (error: Exception) {
                // Not a video site: see what the address itself is.
                val message = error.message.orEmpty()
                if (listOf("Unsupported URL", "No video formats found", "No video could be found").none { it in message }) {
                    throw error
                }
                val type = contentType(link)
                when {
                    type != null && !type.startsWith("text/html") -> aria2(context, item, folder, listOf(link))
                    found(context, item, folder) -> {}
                    item.settings.playlist -> aria2(context, item, folder, picturesOn(link).ifEmpty { throw error })
                    else -> throw error
                }
            }
        }
        return ready(folder)
    }

    private fun ready(folder: File) = folder.walk().filter {
        it.isFile && it.extension !in setOf("part", "ytdl", "aria2", "torrent", "temp") &&
            !it.name.contains(".part-") && !File(it.path + ".aria2").exists() && it.name != "cookies.txt"
    }.toList()

    /** yt-dlp cannot read a channel's posts, so their pictures or video are found here. */
    private fun youtubePost(context: Context, item: Item, folder: File) {
        val run = item.run
        val connection = open(item.link)
        // Only a computer's browser is given the post as plain data.
        connection.setRequestProperty("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0 Safari/537.36")
        val page = connection.inputStream.use { String(it.readNBytesCompat(5 shl 20)) }
        val pictures = Regex(""""backstageImageRenderer":\{"image":\{"thumbnails":\[(.*?)]""").findAll(page)
            // The last size listed is the largest.
            .mapNotNull { Regex(""""url":"([^"]+)"""").findAll(it.groupValues[1]).lastOrNull()?.groupValues?.get(1) }
            .map { it.replace("\\u0026", "&").replace("\\u003d", "=").replace("\\/", "/") }
            .filter { it.startsWith("https://") }.distinct().toList()
        if (pictures.isEmpty()) {
            val found = Regex(""""backstageAttachment":\{"videoRenderer":\{"videoId":"([\w-]{11})"""").find(page)
                ?: throw IllegalStateException("Nothing was downloaded")
            val watch = "https://www.youtube.com/watch?v=${found.groupValues[1]}"
            run(context, item, videoRequest(context, item, folder, watch))
            return
        }
        val post = Uri.parse(item.link).lastPathSegment.orEmpty().takeLast(8)
        for ((index, address) in pictures.withIndex()) {
            if (item.run != run) return
            val picture = open(address)
            val ending = when (picture.contentType?.substringBefore(';')) {
                "image/png" -> "png"
                "image/webp" -> "webp"
                "image/gif" -> "gif"
                else -> "jpg"
            }
            val file = File(folder, "YouTube post $post ${index + 1}.$ending")
            picture.inputStream.use { input -> file.outputStream().use { input.copyTo(it) } }
            item.percent = (index + 1) * 100 / pictures.size
        }
    }

    private fun video(context: Context, item: Item, folder: File) =
        run(context, item, videoRequest(context, item, folder))

    /**
     * For a page yt-dlp does not know: looks for video addresses in it. Takes the first that
     * downloads, or all of them for a playlist. Says whether any did.
     */
    private fun found(context: Context, item: Item, folder: File): Boolean {
        val page = PageVideos.on(item.link) { open(it) }
        val run = item.run
        var saved = false
        for (link in page.links) {
            if (item.run != run) break
            val got = runCatching {
                run(context, item, videoRequest(context, item, folder, link, page))
            }.isSuccess
            saved = saved || got
            if (got && !item.settings.playlist) break
        }
        return saved
    }

    private fun run(context: Context, item: Item, request: YoutubeDLRequest) {
        val run = item.run
        if (Downloads.isDownloaderOld(context)) {
            item.speed = "Updating the downloader…"
            // Without a connection the one already here has to do.
            runCatching { Downloads.updateDownloader(context) }
            item.speed = ""
        }
        val lock = Downloads.downloader.readLock()
        lock.lock()
        try {
            if (item.run != run) return
            YoutubeDL.getInstance().execute(request, item.process) { _, _, line ->
                if (item.run == run) progress(item, line)
            }
        } finally {
            lock.unlock()
        }
    }

    private fun progress(item: Item, line: String) {
        if (line.startsWith("PROGRESS|")) {
            val field = line.split('|')
            if (field.size < 7) return
            field[1].trim().removeSuffix("%").toFloatOrNull()?.let { item.percent = it.toInt().coerceIn(0, 100) }
            item.speed = field[2].trim().takeUnless { it.startsWith("Unknown") || it == "NA" }.orEmpty()
            item.left = field[3].toDoubleOrNull()?.toLong() ?: -1
            item.done = field[4].toDoubleOrNull()?.toLong() ?: item.done
            item.total = (field[5].toDoubleOrNull() ?: field[6].toDoubleOrNull())?.toLong() ?: item.total
        } else {
            // aria2: [#id 1.2MiB/33MiB(3%) CN:4 DL:1.1MiB ETA:28s]
            val found = Regex("""\[#\w+ ([\d.]+\w*B)/([\d.]+\w*B)\((\d+)%\)""").find(line) ?: return
            item.done = bytes(found.groupValues[1])
            item.total = bytes(found.groupValues[2])
            item.percent = found.groupValues[3].toInt()
            item.speed = Regex("""DL:([\d.]+\w*B)""").find(line)?.let { "${it.groupValues[1]}/s" }.orEmpty()
            item.left = Regex("""ETA:(?:(\d+)d)?(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?""").find(line)?.let { eta ->
                val (d, h, m, s) = eta.destructured
                listOf(d to 86_400L, h to 3600L, m to 60L, s to 1L).sumOf { (it.first.toLongOrNull() ?: 0) * it.second }
            } ?: -1
        }
    }

    private fun bytes(text: String): Long {
        val number = text.takeWhile { it.isDigit() || it == '.' }.toDoubleOrNull() ?: return 0
        val unit = when (text.getOrNull(text.indexOfFirst { it.isLetter() })) {
            'K' -> 1L shl 10
            'M' -> 1L shl 20
            'G' -> 1L shl 30
            else -> 1L
        }
        return (number * unit).toLong()
    }

    /** A copy for each download, as yt-dlp writes to the file it is given. */
    private fun cookies(context: Context, item: Item, folder: File, request: YoutubeDLRequest) {
        val saved = File(context.filesDir, "cookies.txt")
        if (item.settings.login == "cookies.txt file" && isCookies(saved)) {
            val copy = saved.copyTo(File(folder, "cookies.txt"), overwrite = true)
            request.addOption("--cookies", copy.absolutePath)
        }
    }

    private fun photoRequest(context: Context, item: Item, folder: File) = YoutubeDLRequest(item.link).apply {
        addOption("--ignore-config")
        addOption("--ignore-no-formats-error")
        addOption("--match-filters", "!format_id")
        addOption("--write-thumbnail")
        addOption("--skip-download")
        addOption("-o", "${folder.absolutePath}/%(title).80B [%(id)s].%(ext)s")
        cookies(context, item, folder, this)
    }

    /** For the item's link, or for a video [found] in its page. */
    private fun videoRequest(
        context: Context,
        item: Item,
        folder: File,
        link: String = item.link,
        found: PageVideos.Page? = null,
    ) = YoutubeDLRequest(link).apply {
        val settings = item.settings
        addOption("--ignore-config")
        addOption("--newline")
        addOption("--progress")
        addOption(
            "--progress-template",
            "download:PROGRESS|%(progress._percent_str)s|%(progress._speed_str)s|%(progress.eta)s|" +
                "%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s",
        )
        addOption("--no-mtime")
        addOption(if (settings.playlist) "--yes-playlist" else "--no-playlist")
        val format = settings.format
        val original = !Options.isAudio(format) && settings.height == Options.ORIGINAL
        if (original) {
            // The format and frame rate do not apply: the video stays as the site has it.
            addOption("-f", "bv*+ba/b")
        } else if (Options.isAudio(format)) {
            addOption("-f", "ba/b")
            addOption("-x")
            // Without a format named, the site's audio is copied as it is.
            if (settings.audioKbps != Options.ORIGINAL_AUDIO) {
                addOption("--audio-format", format)
                addOption("--audio-quality", "${settings.audioKbps}K")
            }
        } else {
            val codecs = if (format == "webm") "vcodec:vp9,acodec:opus" else "vcodec:h264,acodec:aac"
            val rate = if (settings.fps > 0) "fps:${settings.fps}," else ""
            val size = if (settings.height > 0) "res:${settings.height}" else "res"
            addOption("-f", "bv*+ba/b")
            addOption("-S", "$size,$rate$codecs")
            when (format) {
                "mp4", "mkv" -> {
                    addOption("--merge-output-format", format)
                    addOption("--remux-video", format)
                }
                "mov" -> {
                    addOption("--merge-output-format", "mp4")
                    addOption("--remux-video", "mov")
                }
                "webm" -> {
                    addOption("--merge-output-format", "webm/mkv")
                    addOption("--recode-video", "webm")
                }
                else -> {
                    addOption("--merge-output-format", "mp4")
                    addOption("--recode-video", format)
                }
            }
        }
        // A video found in a page is named after the page. "%" would start a template field.
        val title = found?.title.orEmpty().take(60).replace(Regex("""[\\/:*?"<>|]"""), " ").replace("%", "%%").trim()
        var name = if (title.isEmpty()) "%(title).80B [%(id)s]" else "$title [%(id).40B]"
        if (found != null) addOption("--referer", found.referer)
        val start = parseTime(settings.clipStart)
        val end = parseTime(settings.clipEnd)
        val clip = start != null || end != null
        if (clip) {
            addOption("--download-sections", "*${start ?: 0.0}-${end ?: "inf"}")
            addOption("--force-keyframes-at-cuts")
            name += " clip"
        }
        addOption("-o", "${folder.absolutePath}/$name.%(ext)s")
        // The full path, or the library puts its own arguments in place of these.
        addOption("--downloader", aria2Program(context).absolutePath)
        val own = splitArgs(settings.splits) + "--ca-certificate=${certificates(context).absolutePath}"
        addOption("--downloader-args", "aria2c:${own.joinToString(" ")}")
        addOption("--concurrent-fragments", settings.splits)
        if (settings.speed > 0) addOption("--limit-rate", "${settings.speed}K")
        // A clip's subtitles and chapters would no longer line up with it.
        if (!clip) {
            if (settings.subtitles && !Options.isAudio(format)) {
                addOption("--sub-langs", "en.*")
                addOption("--embed-subs")
            }
            if (settings.chapters) addOption("--embed-chapters")
            if (settings.sponsors) addOption("--sponsorblock-remove", "sponsor")
        }
        cookies(context, item, folder, this)
    }

    private fun splitArgs(parts: Int) = listOf(
        "--max-tries=10", "--retry-wait=5", "--connect-timeout=30", "--auto-save-interval=1",
        "--max-connection-per-server=${minOf(parts, 16)}", "--split=$parts", "--min-split-size=1M",
        "--async-dns=false",
    )

    private fun aria2Program(context: Context) = File(context.applicationInfo.nativeLibraryDir, "libaria2c.so")

    private fun certificates(context: Context) =
        File(context.noBackupFilesDir, "youtubedl-android/packages/python/usr/etc/tls/cert.pem")

    private fun torrent(context: Context, item: Item, folder: File) {
        val link = item.link
        val source = if (link.startsWith("file:")) Uri.parse(link).path!! else link
        aria2(
            context, item, folder, listOf(source),
            listOf(
                "--seed-time=0", "--max-overall-upload-limit=100K", "--follow-torrent=mem",
                "--bt-stop-timeout=300", "--bt-save-metadata=false",
                "--dht-file-path=${File(context.filesDir, "dht.dat").absolutePath}",
            ),
        )
    }

    /** Runs the aria2 that comes with the app, for files and torrents. */
    private fun aria2(context: Context, item: Item, folder: File, links: List<String>, more: List<String> = listOf()) {
        val packages = File(context.noBackupFilesDir, "youtubedl-android/packages")
        val settings = item.settings
        val run = item.run
        for ((index, link) in links.withIndex()) {
            if (item.run != run) return
            val command = mutableListOf(
                aria2Program(context).absolutePath,
                "--no-conf", "--dir=${folder.absolutePath}", "--continue=true", "--summary-interval=1",
                "--console-log-level=warn", "--download-result=hide",
                "--ca-certificate=${certificates(context).absolutePath}",
                "--max-overall-download-limit=${settings.speed}K",
            )
            // A torrent takes pieces from many computers at once, whatever this says.
            command += splitArgs(settings.splits)
            command += more
            // "--" stops a link from ever being read as an option.
            command += listOf("--", link)
            val builder = ProcessBuilder(command).redirectErrorStream(true)
            builder.environment()["LD_LIBRARY_PATH"] =
                listOf("aria2c", "python", "ffmpeg").joinToString(":") { File(packages, "$it/usr/lib").absolutePath }
            val process = builder.start()
            val key = item.process
            programs[key] = process
            var problem = ""
            process.inputStream.bufferedReader().forEachLine { line ->
                if (item.run != run) return@forEachLine
                if ("[ERROR]" in line || "errorCode" in line) problem = line.substringAfter("] ")
                progress(item, line)
                if (links.size > 1) item.percent = index * 100 / links.size
            }
            val code = process.waitFor()
            programs.remove(key)
            if (code != 0 && item.run == run && links.size == 1) {
                throw IllegalStateException(problem.ifBlank { "aria2 stopped with error $code" })
            }
        }
    }

    private fun open(link: String) = (URL(link).openConnection() as HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 15_000
        setRequestProperty("User-Agent", "Mozilla/5.0 (Linux; Android) TessaDownloader")
    }

    private fun contentType(link: String): String? = runCatching {
        val connection = open(link)
        connection.requestMethod = "HEAD"
        connection.contentType.also { connection.disconnect() }
    }.getOrNull()

    /** The pictures a web page shows. */
    private fun picturesOn(page: String): List<String> = runCatching {
        val html = open(page).inputStream.use { String(it.readNBytesCompat(5 shl 20)) }
        Regex("""<img[^>]+?src\s*=\s*["']([^"']+)["']""", RegexOption.IGNORE_CASE).findAll(html)
            .mapNotNull { runCatching { URL(URL(page), it.groupValues[1]).toString() }.getOrNull() }
            .filter { it.startsWith("http") && hasPictureName(it) }
            .distinct().take(200).toList()
    }.getOrDefault(listOf())

    private fun java.io.InputStream.readNBytesCompat(limit: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(8192)
        while (out.size() < limit) {
            val read = read(buffer)
            if (read < 0) break
            out.write(buffer, 0, read)
        }
        return out.toByteArray()
    }

    /** The size of a picture link, as "1080×1920". Null if the link is not a picture. */
    fun pictureSize(link: String): String? = runCatching {
        if (!link.startsWith("http") || "youtu" in link || "instagram.com" in link) return null
        if (!hasPictureName(link) && contentType(link)?.startsWith("image/") != true) return null
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        open(link).inputStream.use { BitmapFactory.decodeStream(it, null, options) }
        if (options.outWidth > 0) "${options.outWidth}×${options.outHeight}" else "Not known"
    }.getOrNull()

    // ---- Saving where other apps can see it ----

    /** Copies a finished file to Download/Tessa, or to the folder the user picked. */
    fun publish(context: Context, item: Item, file: File): Uri {
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
            ?: "application/octet-stream"
        // The folders inside a torrent are kept.
        val below = file.parentFile!!.relativeTo(item.folder(context)).path
        val resolver = context.contentResolver
        val target = if (item.settings.folder.isNotEmpty()) {
            val tree = Uri.parse(item.settings.folder)
            var parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
            for (name in below.split('/').filter { it.isNotEmpty() }) {
                parent = DocumentsContract.createDocument(resolver, parent, DocumentsContract.Document.MIME_TYPE_DIR, name)!!
            }
            DocumentsContract.createDocument(resolver, parent, type, file.name)!!
        } else {
            val place = listOf(Environment.DIRECTORY_DOWNLOADS, "Tessa", below).filter { it.isNotEmpty() }
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, file.name)
                put(MediaStore.Downloads.MIME_TYPE, type)
                put(MediaStore.Downloads.RELATIVE_PATH, place.joinToString("/"))
                put(MediaStore.Downloads.IS_PENDING, 1)
            }
            resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)!!
        }
        try {
            resolver.openOutputStream(target)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
        } catch (error: Exception) {
            runCatching { delete(context, target) }
            throw error
        }
        if (item.settings.folder.isEmpty()) {
            resolver.update(target, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        }
        return target
    }

    fun delete(context: Context, file: Uri) {
        if (DocumentsContract.isDocumentUri(context, file)) {
            DocumentsContract.deleteDocument(context.contentResolver, file)
        } else {
            context.contentResolver.delete(file, null, null)
        }
    }
}
