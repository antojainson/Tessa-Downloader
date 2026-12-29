package app.tessa.downloader

import android.Manifest
import android.app.Activity
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast
import com.yausername.youtubedl_android.YoutubeDL
import kotlin.concurrent.thread

class MainActivity : Activity() {
    private val heights = listOf("Best quality" to 0, "1080p" to 1080, "720p" to 720, "480p" to 480, "360p" to 360)
    private val green = Color.parseColor("#7EBA3A")
    private val muted = Color.parseColor("#9A9DAC")
    private val handler = Handler(Looper.getMainLooper())
    private val rows = HashMap<Int, Row>()

    private lateinit var link: EditText
    private lateinit var audio: RadioButton
    private lateinit var quality: Spinner
    private lateinit var list: LinearLayout

    /** The views of one download. */
    private class Row(val box: LinearLayout, val name: TextView, val bar: ProgressBar, val status: TextView, val action: Button)

    private val refresh = object : Runnable {
        override fun run() {
            show()
            handler.postDelayed(this, 500)
        }
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(screen())
        take(intent)
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        }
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
    private fun take(intent: Intent) {
        if (intent.action != Intent.ACTION_SEND) return
        val shared = Downloads.linkIn(intent.getStringExtra(Intent.EXTRA_TEXT).orEmpty()) ?: return
        link.setText(shared)
    }

    private fun start() {
        val address = Downloads.linkIn(link.text.toString())
        if (address == null) {
            say("Paste a link that starts with http")
            return
        }
        val item = Downloads.add(address, audio.isChecked, heights[quality.selectedItemPosition].second)
        startForegroundService(Intent(this, DownloadService::class.java).putExtra(DownloadService.ID, item.id))
        link.setText("")
        show()
    }

    private fun paste() {
        val clip = getSystemService(ClipboardManager::class.java).primaryClip
        val text = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
        val found = Downloads.linkIn(text)
        if (found == null) say("There is no link to paste") else link.setText(found)
    }

    /** Sites change often, and a newer yt-dlp keeps up with them. */
    private fun update(button: Button) {
        button.isEnabled = false
        button.text = "Updating…"
        thread {
            val message = runCatching {
                Downloads.prepare(this)
                YoutubeDL.getInstance().updateYoutubeDL(applicationContext, YoutubeDL.UpdateChannel.STABLE)
            }.fold(
                { if (it == YoutubeDL.UpdateStatus.ALREADY_UP_TO_DATE) "Already up to date" else "Downloader updated" },
                { "Update failed. Check your internet connection." },
            )
            runOnUiThread {
                button.isEnabled = true
                button.text = "Update downloader"
                say(message)
            }
        }
    }

    private fun open(item: Item) {
        val saved = item.saved ?: return
        val view = Intent(Intent.ACTION_VIEW)
            .setDataAndType(saved, contentResolver.getType(saved))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        runCatching { startActivity(view) }.onFailure { say("No app can open this file") }
    }

    private fun act(item: Item) {
        when {
            item.state == State.DONE -> open(item)
            !item.done -> {
                item.state = State.CANCELLED
                thread { YoutubeDL.getInstance().destroyProcessById(item.process) }
            }
            else -> {
                link.setText(item.link)
                Downloads.items.remove(item)
            }
        }
        show()
    }

    private fun show() {
        val items = Downloads.items.toList()
        for (id in rows.keys - items.map { it.id }.toSet()) list.removeView(rows.remove(id)?.box)
        for (item in items.sortedBy { it.id }) {
            val row = rows.getOrPut(item.id) { row(item).also { list.addView(it.box, 0, wide(top = 10)) } }
            row.name.text = item.name
            row.bar.progress = item.percent
            row.bar.visibility = if (item.done) View.GONE else View.VISIBLE
            row.status.text = when (item.state) {
                State.ACTIVE -> "Downloading ${item.percent}%"
                State.FAILED -> "Failed: ${item.note}"
                else -> item.state.label
            }
            row.action.text = when {
                item.state == State.DONE -> "Open"
                !item.done -> "Cancel"
                else -> "Try again"
            }
        }
    }

    // ---- The screen ----

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private fun wide(top: Int = 0) =
        LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(top) }

    private fun panel() = GradientDrawable().apply {
        setColor(Color.parseColor("#1D1F2A"))
        cornerRadius = dp(14).toFloat()
    }

    private fun text(words: String, size: Float, colour: Int = Color.WHITE) = TextView(this).apply {
        text = words
        textSize = size
        setTextColor(colour)
    }

    private fun button(words: String, press: (Button) -> Unit) = Button(this).apply {
        text = words
        isAllCaps = false
        setOnClickListener { press(this) }
    }

    private fun row(item: Item): Row {
        val name = text("", 15f).apply {
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        val bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            progressTintList = ColorStateList.valueOf(green)
        }
        val status = text("", 13f, muted)
        val action = button("") { act(item) }
        val bottom = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(status, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            addView(action)
        }
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = panel()
            setPadding(dp(14), dp(12), dp(14), dp(8))
            addView(name)
            addView(bar, wide(top = 6))
            addView(bottom)
        }
        return Row(box, name, bar, status, action)
    }

    private fun screen(): View {
        link = EditText(this).apply {
            hint = "Paste your link here"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            setSingleLine()
            setTextColor(Color.WHITE)
            setHintTextColor(muted)
        }
        val video = RadioButton(this).apply {
            id = View.generateViewId()
            text = "Video (MP4)"
        }
        audio = RadioButton(this).apply {
            id = View.generateViewId()
            text = "Audio (MP3)"
        }
        quality = Spinner(this).apply {
            adapter = ArrayAdapter(context, android.R.layout.simple_spinner_dropdown_item, heights.map { it.first })
        }
        val kind = RadioGroup(this).apply {
            orientation = RadioGroup.HORIZONTAL
            addView(video)
            addView(audio)
            check(video.id)
            setOnCheckedChangeListener { _, _ -> quality.visibility = if (audio.isChecked) View.GONE else View.VISIBLE }
        }
        val download = button("Download") { start() }.apply {
            textSize = 17f
            backgroundTintList = ColorStateList.valueOf(green)
            setTextColor(Color.parseColor("#10140A"))
        }
        val title = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(ImageView(context).apply { setImageResource(R.drawable.logo) }, LinearLayout.LayoutParams(dp(44), dp(44)))
            addView(text("Tessa Downloader", 22f).apply { setPadding(dp(12), 0, 0, 0) })
        }
        val form = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = panel()
            setPadding(dp(14), dp(12), dp(14), dp(12))
            addView(link, wide())
            addView(button("Paste") { paste() }, wide())
            addView(kind, wide(top = 6))
            addView(quality, wide(top = 6))
            addView(download, wide(top = 10))
        }
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(16), dp(16), dp(16))
            addView(title)
            addView(form, wide(top = 16))
            addView(list, wide(top = 6))
            addView(button("Update downloader") { update(it) }, wide(top = 16))
        }
        return ScrollView(this).apply {
            addView(page, MATCH_PARENT, WRAP_CONTENT)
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

    private fun say(words: String) = Toast.makeText(this, words, Toast.LENGTH_LONG).show()
}
