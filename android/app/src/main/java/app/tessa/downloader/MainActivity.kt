package app.tessa.downloader

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import app.tessa.downloader.Words.tr
import com.yausername.youtubedl_android.YoutubeDL
import java.io.File
import java.util.Calendar
import kotlin.concurrent.thread

private const val DISCORD = "https://discord.gg/uv6tG258Vv"
private const val PICK_FOLDER = 1
private const val PICK_TORRENT = 2
private const val PICK_COOKIES = 3

class MainActivity : Activity() {
    private lateinit var look: Look
    private lateinit var page: LinearLayout
    private lateinit var scroll: ScrollView
    private val handler = Handler(Looper.getMainLooper())
    private val tabs = mutableListOf<Pair<Look.Icon, TextView>>()
    private var tab = 0
    private lateinit var settings: Settings

    // The Download and Torrents pages.
    private var link = ""
    private var torrentLink = ""
    private var startAt = ""
    private var advancedOpen = false
    private var linkBox: EditText? = null
    private var options: LinearLayout? = null
    private var downloadButton: View? = null
    /** A link, and whether its audio (true) or video was asked for. */
    private var kind: Pair<String, Boolean>? = null
    private var picture: String? = null
    private val check = Runnable { checkPicture() }

    // The Downloads page.
    private var search = ""
    private var list: LinearLayout? = null
    private val rows = HashMap<Int, Row>()

    private class Row(
        val box: LinearLayout, val name: TextView, val status: TextView, val bar: Motion.Bar,
        val size: TextView, val speed: TextView, val action: TextView,
    )

    /** The list has not been filled yet, so its rows come in one after another. */
    private var fresh = false

    private val refresh = object : Runnable {
        override fun run() {
            show()
            handler.postDelayed(this, 500)
        }
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        look = Look(this)
        settings = Settings.load(this)
        Words.load(this, settings.language)
        Downloads.load(this)
        setContentView(screen())
        open(0)
        take(intent)
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        }
        if (state == null) checkRelease()
        // Ready the tools now, so the first download starts sooner.
        thread { runCatching { Downloads.prepare(this) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    override fun onResume() {
        super.onResume()
        refresh.run()
    }

    override fun onPause() {
        handler.removeCallbacks(refresh)
        super.onPause()
    }

    /** A link shared from another app goes into the box. It waits for the Download button. */
    /** The widget's "Paste" was tapped. */
    private var pasteWanted = false

    // Android only lets the app in front read the clipboard, so this waits until it is.
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && pasteWanted) {
            pasteWanted = false
            pasted { linkBox?.setText(it) }
        }
    }

    private fun take(intent: Intent) {
        if (intent.action in listOf(Widget.PASTE, Widget.LIST, Widget.CLEAR)) {
            pasteWanted = intent.action == Widget.PASTE
            open(if (pasteWanted) 0 else 2)
            // The app asks before it clears anything.
            if (intent.action == Widget.CLEAR) clearList()
            // So that turning the phone does not do it again.
            intent.action = Intent.ACTION_MAIN
            return
        }
        if (intent.action != Intent.ACTION_SEND) return
        val shared = Downloads.linkIn(intent.getStringExtra(Intent.EXTRA_TEXT).orEmpty()) ?: return
        if (Engine.isTorrent(shared)) {
            torrentLink = shared
            open(1)
        } else {
            open(0)
            linkBox?.setText(shared)
        }
    }

    // ---- The frame: logo at the top, tabs at the bottom ----

    private fun screen(): View {
        page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(look.dp(14), look.dp(6), look.dp(14), look.dp(20))
        }
        scroll = ScrollView(this).apply { addView(page, MATCH_PARENT, WRAP_CONTENT) }
        val top = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(look.dp(16), look.dp(12), look.dp(14), look.dp(10))
            addView(ImageView(context).apply { setImageResource(R.drawable.logo) }, look.dp(34), look.dp(34))
            addView(look.heading("Tessa Downloader").apply { setPadding(look.dp(10), 0, 0, 0) }, look.share())
            val discord = look.button("Discord", primary = true) { browse(DISCORD) }
            // Discord's own colour.
            val blurple = Color.rgb(88, 101, 242)
            discord.background = look.box(8, blurple, blurple)
            discord.setTextColor(Color.WHITE)
            val mark = getDrawable(R.drawable.discord)!!.apply { setBounds(0, 0, look.dp(18), look.dp(18)) }
            discord.setCompoundDrawables(mark, null, null, null)
            discord.compoundDrawablePadding = look.dp(6)
            discord.minHeight = look.dp(36)
            addView(discord)
        }
        val bottom = LinearLayout(this).apply {
            // The PC sidebar's tint, laid along the bottom.
            background = GradientDrawable(
                GradientDrawable.Orientation.LEFT_RIGHT,
                intArrayOf(Color.rgb(55, 52, 88), Color.rgb(36, 36, 52), Color.rgb(26, 43, 46)),
            ).apply {
                cornerRadius = look.dp(16).toFloat()
                setStroke(look.dp(1), look.white(34))
            }
            setPadding(look.dp(6), look.dp(6), look.dp(6), look.dp(6))
        }
        listOf("Download", "Torrents", "Downloads", "Settings").forEachIndexed { index, name ->
            val icon = Look.Icon(this, index)
            val words = look.label(name, 11f).apply {
                gravity = Gravity.CENTER
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            }
            val item = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL
                setPadding(0, look.dp(6), 0, look.dp(4))
                addView(icon, MATCH_PARENT, look.dp(22))
                addView(words)
                setOnClickListener { open(index) }
            }
            tabs.add(icon to words)
            bottom.addView(item, look.share())
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = look.background()
            // Arabic is read from the right.
            layoutDirection = if (Words.code == "ar") View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
            addView(top)
            addView(scroll, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            // The tabs float on their own pane.
            addView(bottom, look.wide().apply { setMargins(look.dp(12), look.dp(4), look.dp(12), look.dp(10)) })
            // Keeps clear of the status bar, navigation bar and keyboard.
            setOnApplyWindowInsetsListener { view, insets ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
                    view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                }
                insets
            }
            fitsSystemWindows = Build.VERSION.SDK_INT < 30
        }
    }

    private fun open(index: Int) {
        // Drawing the same page again, after a choice, does not animate.
        val moved = index != tab || page.childCount == 0
        tab = index
        page.removeAllViews()
        rows.clear()
        list = null
        linkBox = null
        options = null
        when (index) {
            0 -> downloadPage()
            1 -> torrentPage()
            2 -> downloadsPage()
            else -> settingsPage()
        }
        tabs.forEachIndexed { i, (icon, words) ->
            val colour = if (i == index) look.highlight else look.muted
            icon.colour = colour
            words.setTextColor(if (i == index) look.text else look.muted)
            (icon.parent as View).background = if (i == index) look.box(8, look.white(44), look.highlight) else null
            if (i == index && moved) Motion.press(icon.parent as View)
        }
        scroll.scrollTo(0, 0)
        fresh = true
        show()
        fresh = false
        if (moved) for (i in 0 until page.childCount) Motion.enter(page.getChildAt(i), i * 40L)
    }

    // ---- Link to download ----

    private fun pasted(into: (String) -> Unit) {
        val clip = getSystemService(ClipboardManager::class.java).primaryClip
        val words = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
        val found = Downloads.linkIn(words)
        if (found == null) say("There is no link to paste") else into(found)
    }

    private fun linkCard(title: String, value: String, change: (String) -> Unit): Pair<LinearLayout, EditText> {
        val card = look.card()
        card.addView(look.title(title), look.wide())
        val box = look.input("", value, change)
        card.addView(box, look.wide(top = 12))
        return card to box
    }

    private fun downloadPage() {
        val (card, box) = linkCard("PASTE YOUR LINK HERE", link) { text ->
            if (text == link) return@linkCard
            link = text.trim()
            picture = null
            handler.removeCallbacks(check)
            handler.postDelayed(check, 600)
            showOptions()
        }
        linkBox = box
        card.addView(LinearLayout(this).apply {
            addView(look.button("Paste") { pasted { box.setText(it) } }, look.share())
            addView(look.button("Clear") { box.setText("") }, look.share(left = 8))
        }, look.wide(top = 8))
        val main = look.button("Download", primary = true) { startLink(link) }
        downloadButton = main
        card.addView(main, look.wide(top = 12))
        page.addView(card, look.wide())
        options = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        page.addView(options, look.wide(top = 12))
        showOptions()
    }

    /** A picture has a size to show in place of a format and quality. */
    private fun checkPicture() {
        val asked = link
        thread {
            val size = Engine.pictureSize(asked)
            runOnUiThread {
                if (asked == link && size != null) {
                    picture = size
                    showOptions()
                }
            }
        }
    }

    /** The choices for the link in the box, shown once there is one. */
    private fun showOptions() {
        val holder = options ?: return
        val appearing = holder.childCount == 0
        holder.removeAllViews()
        val size = picture
        // Files and pictures have no video or audio to choose between.
        val hasKinds = size == null && Downloads.linkIn(link) != null && !Engine.isFile(link)
        val audio = kind?.takeIf { it.first == link }?.second
        // Nothing can be downloaded until one of them is chosen.
        downloadButton?.visibility = if (hasKinds && audio == null) View.GONE else View.VISIBLE
        if (Downloads.linkIn(link) == null) return
        val card = look.card()
        if (hasKinds) {
            card.addView(LinearLayout(this).apply {
                addView(look.button("Video", primary = audio != true) { takeKind(false) }, look.share())
                addView(look.button("Audio", primary = audio != false) { takeKind(true) }, look.share(left = 8))
            }, look.wide())
            if (audio == null) {
                holder.addView(card, look.wide())
                if (appearing) Motion.enter(card)
                return
            }
        }
        if (size != null) {
            card.addView(look.row("Picture", look.label(size)))
        } else {
            if (audio != null && hasKinds) kindRows(card, audio)
            // Only a video or a page has these. A file is simply downloaded.
            if (!Engine.isFile(link)) {
                card.addView(look.tick("Download everything: whole playlist, or all pictures on a page", settings.playlist) {
                    settings.playlist = it
                }, look.wide(top = 8))
                card.addView(look.row("Clip", LinearLayout(this).apply {
                    addView(look.time(settings.clipStart) { settings.clipStart = it }, look.share())
                    addView(look.time(settings.clipEnd) { settings.clipEnd = it }, look.share(left = 8))
                }))
                card.addView(look.label("e.g. 01:30 (empty = full video)", 12f, look.muted), look.wide(top = 4))
            }
        }
        if (!Engine.isFile(link)) card.addView(loginRow())
        card.addView(startRow())
        if (Engine.isFile(link)) advanced(card, splits = true)
        holder.addView(card, look.wide())
        if (appearing) Motion.enter(card)
    }

    /** The "Video" or "Audio" button. The quality starts at the original. */
    private fun takeKind(audio: Boolean) {
        if (kind == link to audio) return
        kind = link to audio
        settings.format = if (audio) settings.audioFormat else settings.videoFormat
        settings.height = Options.ORIGINAL
        settings.fps = 0
        settings.audioKbps = Options.ORIGINAL_AUDIO
        showOptions()
    }

    /** The quality, and the file type unless the original one is kept. */
    private fun kindRows(card: LinearLayout, audio: Boolean) {
        val original = if (audio) {
            card.addView(look.row("Audio quality", look.choice(Options.AUDIO_RATES, settings.audioKbps, Options::audioLabel) {
                settings.audioKbps = it
                showOptions()
            }))
            settings.audioKbps == Options.ORIGINAL_AUDIO
        } else {
            val now = settings.height to settings.fps
            card.addView(look.row("Quality", look.choice(Options.QUALITIES, now, { Options.qualityLabel(it.first, it.second) }) {
                settings.height = it.first
                settings.fps = it.second
                showOptions()
            }))
            settings.height == Options.ORIGINAL
        }
        if (original) {
            card.addView(look.label("Original keeps the file type the site uses.", 12f, look.muted), look.wide(top = 4))
        } else {
            val formats = Options.FORMATS.filter { Options.isAudio(it) == audio }
            card.addView(look.row("Format", look.choice(formats, settings.format, Options::formatLabel) {
                settings.choose(it)
                settings.save(this)
            }))
        }
    }

    private fun startRow() = look.row("Start at", look.input("hh:mm", startAt) { startAt = it })

    private fun loginRow(): View = look.row("Login", look.choice(Options.LOGINS, settings.login, { it }) {
        settings.login = it
        settings.save(this)
        if (it != "None" && !isCookies(File(filesDir, "cookies.txt"))) pick(PICK_COOKIES)
    })

    private fun speedRow(name: String) = look.row(
        name, look.number(Options.SPEEDS, settings.speed, Options.MOST_SPEED, "KB/s", Options::speedLabel) {
            settings.speed = it
            settings.save(this)
        })

    private fun atOnceRow() = look.row(
        "At a time", look.number(Options.AT_ONCE, settings.atOnce, Options.MOST_AT_ONCE, "files", Options::atOnceLabel) {
            settings.atOnce = it
            settings.save(this)
            if (Downloads.items.any { item -> item.state == State.QUEUED }) Downloads.wake(this)
        })

    /** A bar which opens and closes the advanced settings. */
    private fun advanced(card: LinearLayout, splits: Boolean) {
        val inside = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = if (advancedOpen) View.VISIBLE else View.GONE
            addView(speedRow("Download speed"))
            if (splits) {
                fun name(count: Int) = if (count == 1) Words.tr("No split") else count.toString()
                addView(look.row("Split", look.choice(Options.SPLITS, settings.splits, ::name) {
                    settings.splits = it
                    settings.save(this@MainActivity)
                }))
            }
        }
        fun words() = (if (advancedOpen) "▼  " else "►  ") + tr("Advanced")
        val bar = look.button(words(), primary = true) {}
        bar.setOnClickListener {
            advancedOpen = !advancedOpen
            inside.visibility = if (advancedOpen) View.VISIBLE else View.GONE
            bar.text = words()
        }
        card.addView(bar, look.wide(top = 12))
        card.addView(inside, look.wide())
    }

    /** Milliseconds at which "hh:mm" next comes round, or 0 for now. */
    private fun startTime(): Long {
        if (startAt.isBlank()) return 0
        val found = requireNotNull(Regex("""^([01]?\d|2[0-3]):([0-5]\d)$""").find(startAt.trim())) {
            tr("{} is not a time. Use 24-hour hh:mm, such as 23:30.", startAt)
        }
        val (hour, minute) = found.destructured
        val time = Calendar.getInstance().apply {
            set(Calendar.HOUR_OF_DAY, hour.toInt())
            set(Calendar.MINUTE, minute.toInt())
            set(Calendar.SECOND, 0)
        }
        if (time.timeInMillis <= System.currentTimeMillis()) time.add(Calendar.DAY_OF_MONTH, 1)
        return time.timeInMillis
    }

    private fun startLink(address: String, name: String? = null) {
        val found = if (address.startsWith("file:")) address else Downloads.linkIn(address)
        if (found == null) {
            say("Paste a link first")
            return
        }
        val when_ = try {
            val from = parseTime(settings.clipStart) ?: 0.0
            val to = parseTime(settings.clipEnd)
            require(to == null || to > from) { "The end time must be later than the start time." }
            startTime()
        } catch (error: IllegalArgumentException) {
            say(error.message.orEmpty())
            return
        }
        if ("instagram.com/stories/" in found && settings.login == "None") {
            say("Instagram stories need a login. Choose a cookies.txt file under Login.")
            return
        }
        val item = Downloads.create(found, settings.copy())
        item.notBefore = when_
        if (name != null) item.name = name
        Downloads.start(this, item)
        settings.playlist = false
        settings.clipStart = ""
        settings.clipEnd = ""
        startAt = ""
        link = ""
        torrentLink = ""
        picture = null
        flyToDownloads()
    }

    /** The new download's icon arcs to the Downloads tab, which then opens. */
    private fun flyToDownloads() {
        val window = window.decorView as ViewGroup
        val to = (tabs[2].first.parent as View).let { entry ->
            val at = IntArray(2).also(entry::getLocationInWindow)
            floatArrayOf(at[0] + entry.width / 2f, at[1] + entry.height / 2f)
        }
        // Empties the form at once, so it cannot be sent twice.
        open(tab)
        Motion.fly(window, floatArrayOf(window.width / 2f, window.height * 0.45f), to, look.highlight) { open(2) }
    }

    // ---- Torrents ----

    private fun torrentPage() {
        val (card, box) = linkCard("PASTE A MAGNET OR TORRENT LINK", torrentLink) { torrentLink = it.trim() }
        card.addView(look.button("Select .torrent file") { pick(PICK_TORRENT) }, look.wide(top = 8))
        card.addView(look.button("Download", primary = true) {
            val text = box.text.toString().trim()
            if (Engine.isTorrent(text) && !text.startsWith("file:")) startLink(text)
            else say("Paste a magnet link or a link to a .torrent file")
        }, look.wide(top = 12))
        card.addView(startRow())
        advanced(card, splits = false)
        page.addView(card, look.wide())
    }

    // ---- Downloads ----

    private fun downloadsPage() {
        Downloads.unseen = false
        val card = look.card()
        // A small button in the corner, above the list it empties.
        val clear = look.label("Clear download list", 12f, look.highlight).apply {
            gravity = Gravity.END
            setPadding(0, 0, 0, paddingBottom + (8 * resources.displayMetrics.density).toInt())
            setOnClickListener { clearList() }
        }
        card.addView(clear, look.wide())
        card.addView(atOnceRow().apply { layoutParams = look.wide() })
        card.addView(look.input("Search", search) {
            search = it
            show()
        }, look.wide(top = 10))
        page.addView(card, look.wide())
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        page.addView(list, look.wide(top = 2))
    }

    private fun clearList() {
        AlertDialog.Builder(this).setMessage(tr("Clear the list? Your files are kept."))
            .setPositiveButton(tr("Clear")) { _, _ ->
                Downloads.items.filter { it.finished }.forEach { Downloads.remove(this, it) }
                show()
            }
            .setNegativeButton(tr("Cancel"), null).show()
    }

    private fun row(item: Item): Row {
        val name = look.label("", 14f).apply {
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        val status = look.label("", 12f, look.muted)
        val bar = Motion.Bar(this)
        val size = look.label("", 12f, look.muted)
        val speed = look.label("", 12f, look.muted).apply { gravity = Gravity.END }
        fun flat(words: String, press: () -> Unit) = look.button(words) { press() }.apply { minHeight = look.dp(36) }
        val action = flat("") { act(item) }
        val buttons = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(status, look.share())
            addView(action)
            addView(flat("⋯") { more(item) }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginStart = look.dp(6) })
            addView(flat("×") {
                Downloads.remove(this@MainActivity, item)
                show()
            }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginStart = look.dp(6) })
        }
        val box = look.card().apply {
            addView(name)
            addView(bar, look.wide(top = 4))
            addView(LinearLayout(context).apply {
                addView(size, look.share())
                addView(speed, look.share())
            }, look.wide(top = 2))
            addView(buttons, look.wide(top = 8))
        }
        return Row(box, name, status, bar, size, speed, action)
    }

    private fun act(item: Item) {
        when (item.state) {
            State.DONE -> view(item)
            State.ACTIVE, State.QUEUED -> Downloads.stop(this, item, State.PAUSED)
            State.PAUSED -> Downloads.start(this, item)
            State.FAILED, State.CANCELLED -> {
                item.percent = 0
                Downloads.start(this, item)
            }
        }
        show()
    }

    private fun view(item: Item) {
        val saved = item.saved ?: return
        val view = Intent(Intent.ACTION_VIEW)
            .setDataAndType(saved, contentResolver.getType(saved))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        runCatching { startActivity(view) }.onFailure { say("No app can open this file") }
    }

    private fun browse(address: String) {
        runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(address))) }
            .onFailure { say("No browser can open this") }
    }

    private fun more(item: Item) {
        AlertDialog.Builder(this).setItems(arrayOf(tr("Open source page"), tr("Delete"))) { _, index ->
            if (index == 0) {
                if (item.link.startsWith("http")) browse(item.link) else say("This download has no web page")
                return@setItems
            }
            AlertDialog.Builder(this).setMessage(tr("Delete {}?", item.name))
                .setPositiveButton(tr("Delete")) { _, _ ->
                    item.saved?.let { runCatching { Engine.delete(this, it) } }
                    Downloads.remove(this, item)
                    show()
                }
                .setNegativeButton(tr("Cancel"), null).show()
        }.show()
    }

    private fun megabytes(bytes: Long) = when {
        bytes >= 1L shl 30 -> "%.2f GB".format(bytes / (1 shl 30).toDouble())
        bytes >= 1L shl 20 -> "%.1f MB".format(bytes / (1 shl 20).toDouble())
        else -> "%.0f KB".format(bytes / 1024.0)
    }

    private fun timeLeft(seconds: Long) = when {
        seconds < 0 -> ""
        seconds < 60 -> tr("{} sec left", seconds)
        seconds < 3600 -> tr("{} min {} sec left", seconds / 60, seconds % 60)
        else -> tr("{} h {} min left", seconds / 3600, seconds / 60 % 60)
    }

    private fun show() {
        val active = Downloads.items.count { it.state == State.ACTIVE }
        if (tab == 2) Downloads.unseen = false
        tabs.getOrNull(2)?.first?.badge = if (active > 0) "$active" else if (Downloads.unseen) " " else ""
        val list = list ?: return
        val items = Downloads.items.filter { it.name.contains(search, ignoreCase = true) }.sortedBy { it.id }
        for (id in rows.keys - items.map { it.id }.toSet()) list.removeView(rows.remove(id)?.box)
        for (item in items) {
            val row = rows.getOrPut(item.id) {
                row(item).also {
                    list.addView(it.box, 0, look.wide(top = 10))
                    Motion.enter(it.box, if (fresh) minOf(list.childCount, 6) * 50L else 0L)
                }
            }
            row.name.text = item.name
            val done = item.state == State.DONE
            row.bar.set(
                item.percent, item.state == State.ACTIVE, done,
                if (done) look.green else if (item.state == State.ACTIVE) look.highlight else look.muted,
            )
            row.bar.visibility = if (item.finished && !done) View.GONE else View.VISIBLE
            row.status.text = when (item.state) {
                State.ACTIVE, State.PAUSED, State.DONE -> "${tr(item.state.label)} · ${item.percent}%"
                State.FAILED -> "${tr("Failed")}: ${tr(item.note)}"
                else -> tr(item.state.label)
            }
            row.status.setTextColor(
                when (item.state) {
                    State.DONE -> look.green
                    State.FAILED -> look.red
                    else -> look.muted
                }
            )
            row.size.text = when {
                item.total <= 0 -> ""
                item.finished -> megabytes(item.total)
                else -> "${megabytes(item.done)} / ${megabytes(item.total)}"
            }
            row.speed.text = if (item.state == State.ACTIVE) {
                listOf(tr(item.speed), timeLeft(item.left)).filter { it.isNotEmpty() }.joinToString(" · ")
            } else ""
            row.action.text = when (item.state) {
                State.DONE -> tr("Open")
                State.ACTIVE, State.QUEUED -> tr("Pause")
                State.PAUSED -> tr("Resume")
                else -> tr("Retry")
            }
        }
    }

    // ---- Settings ----

    private fun section(title: String, fill: LinearLayout.() -> Unit) {
        val card = look.card()
        card.addView(look.heading(title))
        card.fill()
        page.addView(card, look.wide(top = 10))
    }

    private fun folderName(): String {
        if (settings.folder.isEmpty()) return "Download/Tessa"
        return DocumentsContract.getTreeDocumentId(Uri.parse(settings.folder)).substringAfter(':').ifEmpty { tr("Phone storage") }
    }

    private fun settingsPage() {
        page.addView(look.title("SETTINGS"), look.wide())
        page.addView(
            look.label("Saved automatically and used for your next downloads.", 12f, look.muted)
                .apply { gravity = Gravity.CENTER }, look.wide(top = 2)
        )
        section("Language") {
            addView(look.choice(Words.LANGUAGES.map { it.first }, Words.code, { code ->
                Words.LANGUAGES.first { it.first == code }.second
            }) { code ->
                settings.language = code
                settings.save(this@MainActivity)
                Words.load(this@MainActivity, code)
                Widget.refresh(this@MainActivity)
                // The tabs and headings are drawn again in the new language.
                tabs.clear()
                setContentView(screen())
                open(3)
            }, look.wide(top = 8))
        }
        section("Save to") {
            addView(look.label(folderName()), look.wide(top = 8))
            addView(LinearLayout(context).apply {
                // Or a name on two lines is cut off beside one on a single line.
                isBaselineAligned = false
                addView(look.button("Browse") { pick(PICK_FOLDER) }, look.share())
                addView(look.button("Use Download/Tessa") {
                    settings.folder = ""
                    settings.save(this@MainActivity)
                    open(3)
                }, look.share(left = 8))
            }, look.wide(top = 8))
        }
        section("Speed") {
            addView(atOnceRow())
            addView(speedRow("Speed limit"))
        }
        section("Video extras") {
            fun extra(words: String, on: Boolean, set: (Boolean) -> Unit) =
                addView(look.tick(words, on) {
                    set(it)
                    settings.save(this@MainActivity)
                }, look.wide(top = 6))
            extra("Add English subtitles", settings.subtitles) { settings.subtitles = it }
            extra("Add chapters", settings.chapters) { settings.chapters = it }
            extra("Cut out sponsor parts (YouTube)", settings.sponsors) { settings.sponsors = it }
        }
        section("Login") {
            addView(loginRow())
            addView(look.button("Choose cookies.txt file") { pick(PICK_COOKIES) }, look.wide(top = 8))
            addView(look.label("Only for private videos and stories.", 12f, look.muted), look.wide(top = 6))
        }
        page.addView(look.button("Check for update") { update() }, look.wide(top = 12))
    }

    /** Offers a newer release of the app, if GitHub has one. Says nothing otherwise. */
    private fun checkRelease() = thread {
        val version = Release.newer(this) ?: return@thread
        runOnUiThread {
            if (isFinishing || isDestroyed) return@runOnUiThread
            AlertDialog.Builder(this).setMessage(tr("Version {} is available.", version))
                .setPositiveButton(tr("Update")) { _, _ -> browse(Release.file()) }
                .setNegativeButton(tr("Later"), null).show()
        }
    }

    /** Sites change often, and a newer yt-dlp keeps up with them. */
    private fun update() {
        checkRelease()
        if (Downloads.items.any { it.state == State.ACTIVE }) {
            say("Wait for the downloads to finish first")
            return
        }
        say("Checking for updates…")
        thread {
            val message = runCatching { Downloads.updateDownloader(this) }.fold(
                {
                    when (it) {
                        null -> "Wait for the downloads to finish first"
                        YoutubeDL.UpdateStatus.ALREADY_UP_TO_DATE -> "Already up to date"
                        else -> "Downloader updated"
                    }
                },
                { "Update failed. Check your internet connection." },
            )
            runOnUiThread { say(message) }
        }
    }

    // ---- Picking files and folders ----

    private fun pick(what: Int) {
        val intent = if (what == PICK_FOLDER) {
            Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
        } else {
            Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        }
        @Suppress("DEPRECATION")
        runCatching { startActivityForResult(intent, what) }.onFailure { say("No file picker on this phone") }
    }

    @Deprecated("The platform's own way, without extra libraries")
    override fun onActivityResult(what: Int, result: Int, data: Intent?) {
        val chosen = data?.data.takeIf { result == RESULT_OK } ?: return
        runCatching {
            when (what) {
                PICK_FOLDER -> {
                    contentResolver.takePersistableUriPermission(
                        chosen, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    )
                    settings.folder = chosen.toString()
                    settings.save(this)
                    open(3)
                }
                PICK_TORRENT -> {
                    val folder = File(filesDir, "torrents").apply { mkdirs() }
                    val copy = File(folder, "${System.currentTimeMillis()}.torrent")
                    contentResolver.openInputStream(chosen)!!.use { input ->
                        copy.outputStream().use { input.copyTo(it) }
                    }
                    require(copy.length() in 1..(10L shl 20) && copy.inputStream().use { it.read() } == 'd'.code) {
                        "That is not a .torrent file"
                    }
                    startLink(Uri.fromFile(copy).toString(), tr("Torrent file"))
                }
                PICK_COOKIES -> {
                    // Checked before it replaces the one saved earlier.
                    val copy = File(cacheDir, "cookies.txt")
                    contentResolver.openInputStream(chosen)!!.use { input ->
                        copy.outputStream().use { input.copyTo(it) }
                    }
                    val good = isCookies(copy)
                    if (good) copy.copyTo(File(filesDir, "cookies.txt"), overwrite = true)
                    copy.delete()
                    say(if (good) "Cookies file saved" else "That is not a cookies.txt file")
                }
            }
        }.onFailure { say(it.message ?: "Could not read that file") }
    }

    private fun say(words: String) = Toast.makeText(this, tr(words), Toast.LENGTH_LONG).show()
}
