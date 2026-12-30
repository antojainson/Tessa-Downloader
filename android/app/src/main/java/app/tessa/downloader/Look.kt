package app.tessa.downloader

import android.app.AlertDialog
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.RippleDrawable
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import app.tessa.downloader.Words.tr

/** The PC app's colours, font and controls. */
class Look(val context: Context) {
    val accent = Color.rgb(126, 186, 58)
    /** Words on the accent: white is hard to read on the logo's green. */
    val onAccent = Color.rgb(14, 22, 8)
    val highlight = Color.rgb(156, 210, 92)
    val text = Color.rgb(232, 236, 229)
    val muted = Color.rgb(172, 184, 164)
    val green = Color.rgb(134, 198, 62)
    val red = Color.rgb(255, 122, 128)
    private val font: Typeface = context.resources.getFont(R.font.inter)

    fun dp(value: Int) = (value * context.resources.displayMetrics.density).toInt()

    fun white(alpha: Int) = Color.argb(alpha, 255, 255, 255)

    fun wide(top: Int = 0) = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(top) }

    fun share(left: Int = 0) = LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginStart = dp(left) }

    fun box(radius: Int, fill: Int, line: Int = white(34)) = panel(dp(radius).toFloat(), fill, line, dp(1))

    /** The window behind the panels. */
    fun background() = Backdrop()

    /** A panel. */
    fun card() = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        background = box(16, white(14), white(38))
        setPadding(dp(16), dp(16), dp(16), dp(16))
    }

    fun label(words: String, size: Float = 14f, colour: Int = text) = TextView(context).apply {
        this.text = tr(words)
        textSize = size
        setTextColor(colour)
        typeface = font
    }

    fun title(words: String) = label(words, 19f).apply {
        gravity = Gravity.CENTER
        setTypeface(font, Typeface.BOLD)
    }

    fun heading(words: String) = label(words, 16f).apply { setTypeface(font, Typeface.BOLD) }

    fun button(words: String, primary: Boolean = false, press: () -> Unit) = label(words, 14f).apply {
        gravity = Gravity.CENTER
        if (primary) {
            setTextColor(onAccent)
            setTypeface(font, Typeface.BOLD)
        }
        val fill: Drawable = if (primary) box(8, accent, accent) else box(8, white(20))
        background = RippleDrawable(ColorStateList.valueOf(white(60)), fill, null)
        minHeight = dp(44)
        setPadding(dp(14), dp(8), dp(14), dp(8))
        setOnClickListener { press() }
        Motion.press(this)
    }

    fun input(hint: String, value: String = "", change: (String) -> Unit = {}) = EditText(context).apply {
        setText(value)
        this.hint = tr(hint)
        textSize = 14f
        typeface = font
        setTextColor(this@Look.text)
        setHintTextColor(muted)
        setSingleLine()
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
        background = box(8, Color.argb(80, 0, 0, 0))
        setPadding(dp(12), dp(10), dp(12), dp(10))
        addTextChangedListener(object : android.text.TextWatcher {
            override fun afterTextChanged(s: android.text.Editable) = change(s.toString())
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
            override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
        })
    }

    /**
     * A time as 00:00. Each digit typed takes the place of the next zero, left to right, and
     * backspace puts the zero back.
     */
    fun time(value: String, change: (String) -> Unit) = input("00:00").apply {
        var digits = value.filter { it.isDigit() }.take(4)
        fun shown() = if (digits.isEmpty()) "" else digits.padEnd(4, '0').let { "${it.take(2)}:${it.drop(2)}" }
        // After the last digit typed, and past the colon.
        fun cursor() = if (digits.isEmpty()) 0 else digits.length + if (digits.length >= 2) 1 else 0
        keyListener = android.text.method.DigitsKeyListener.getInstance("0123456789:")
        setRawInputType(InputType.TYPE_CLASS_NUMBER)
        gravity = Gravity.CENTER
        setText(shown())
        var writing = false
        addTextChangedListener(object : android.text.TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
            override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {
                if (writing) return
                val typed = s.substring(start, start + count).filter { it.isDigit() }
                digits = when {
                    count == 0 -> if (s.isEmpty()) "" else digits.dropLast(before)
                    before > 0 -> typed
                    else -> digits + typed
                }.take(4)
            }
            override fun afterTextChanged(s: android.text.Editable) {
                if (writing) return
                writing = true
                s.replace(0, s.length, shown())
                setSelection(cursor().coerceAtMost(s.length))
                writing = false
                change(shown())
            }
        })
    }

    fun tick(words: String, on: Boolean, change: (Boolean) -> Unit) = CheckBox(context).apply {
        text = tr(words)
        textSize = 14f
        typeface = font
        setTextColor(this@Look.text)
        isChecked = on
        buttonTintList = ColorStateList.valueOf(highlight)
        setOnCheckedChangeListener { _, checked -> change(checked) }
    }

    /** A drop-down box. */
    fun <T> choice(values: List<T>, now: T, name: (T) -> String, pick: (T) -> Unit): TextView {
        val box = button(tr(name(now)) + "  ▾") {}
        box.setOnClickListener {
            AlertDialog.Builder(context)
                .setItems(values.map { tr(name(it)) }.toTypedArray()) { _, index ->
                    box.text = tr(name(values[index])) + "  ▾"
                    pick(values[index])
                }.show()
        }
        return box
    }

    /** A drop-down of numbers which also takes one typed in. */
    fun number(values: List<Int>, now: Int, most: Int, unit: String, name: (Int) -> String, pick: (Int) -> Unit): TextView {
        val box = button(tr(name(now)) + "  ▾") {}
        fun take(value: Int) {
            box.text = tr(name(value)) + "  ▾"
            pick(value)
        }
        box.setOnClickListener {
            val names = values.map { tr(name(it)) } + tr("Custom…")
            AlertDialog.Builder(context).setItems(names.toTypedArray()) { _, index ->
                if (index < values.size) {
                    take(values[index])
                } else {
                    val typed = EditText(context).apply {
                        inputType = InputType.TYPE_CLASS_NUMBER
                        hint = unit
                    }
                    AlertDialog.Builder(context).setTitle(tr("Custom ({})", unit)).setView(typed)
                        .setPositiveButton(tr("OK")) { _, _ ->
                            typed.text.toString().toIntOrNull()?.takeIf { it in 1..most }?.let(::take)
                        }
                        .setNegativeButton(tr("Cancel"), null).show()
                }
            }.show()
        }
        return box
    }

    /** A name on the left and its control on the right. */
    fun row(name: String, control: View) = LinearLayout(context).apply {
        gravity = Gravity.CENTER_VERTICAL
        addView(label(name).apply { setPaddingRelative(0, 0, dp(8), 0) }, LinearLayout.LayoutParams(dp(104), WRAP_CONTENT))
        addView(control, share())
        layoutParams = wide(top = 10)
    }

    /** The sidebar's drawings: a chain, a magnet, a tray and a gear. */
    class Icon(context: Context, private val which: Int) : View(context) {
        var colour = Color.GRAY
            set(value) {
                field = value
                invalidate()
            }
        /** A small green dot, or a number, at the corner. */
        var badge = ""
            set(value) {
                field = value
                invalidate()
            }
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

        override fun onDraw(canvas: Canvas) {
            val unit = height / 20f
            canvas.save()
            canvas.translate(width / 2f, height / 2f)
            canvas.scale(unit, unit)
            paint.color = colour
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = 1.5f
            paint.strokeCap = Paint.Cap.ROUND
            fun line(vararg p: Float) {
                val path = Path().apply { moveTo(p[0], p[1]) }
                for (i in 2 until p.size step 2) path.lineTo(p[i], p[i + 1])
                canvas.drawPath(path, paint)
            }
            when (which) {
                0 -> {
                    canvas.drawRoundRect(-8f, -3.5f, 1.5f, 3.5f, 3.5f, 3.5f, paint)
                    canvas.drawRoundRect(-1.5f, -3.5f, 8f, 3.5f, 3.5f, 3.5f, paint)
                }
                1 -> {
                    canvas.drawArc(-6f, -5f, 6f, 7f, 0f, 180f, false, paint)
                    canvas.drawArc(-2.5f, -1.5f, 2.5f, 3.5f, 0f, 180f, false, paint)
                    line(-6f, 1f, -6f, -7f, -2.5f, -7f, -2.5f, 1f)
                    line(6f, 1f, 6f, -7f, 2.5f, -7f, 2.5f, 1f)
                }
                2 -> {
                    line(0f, -7.5f, 0f, 2.5f)
                    line(-4f, -1.5f, 0f, 2.5f, 4f, -1.5f)
                    line(-7f, 2.5f, -7f, 7f, 7f, 7f, 7f, 2.5f)
                }
                else -> {
                    canvas.drawCircle(0f, 0f, 4.8f, paint)
                    canvas.drawCircle(0f, 0f, 1.6f, paint)
                    repeat(8) {
                        line(0f, -4.8f, 0f, -7.5f)
                        canvas.rotate(45f)
                    }
                }
            }
            canvas.restore()
            if (badge.isNotEmpty()) {
                paint.style = Paint.Style.FILL
                paint.color = Color.rgb(134, 198, 62)
                val x = width / 2f + 9 * unit
                val count = badge.trim()
                canvas.drawCircle(x, 5 * unit, if (count.isEmpty()) 3 * unit else 5 * unit, paint)
                paint.color = Color.BLACK
                paint.textSize = 7 * unit
                paint.textAlign = Paint.Align.CENTER
                canvas.drawText(count, x, 5 * unit + 2.5f * unit, paint)
            }
        }
    }
}
