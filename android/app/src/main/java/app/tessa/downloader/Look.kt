package app.tessa.downloader

import android.app.AlertDialog
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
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

/** The PC app's colours, font and controls. */
class Look(val context: Context) {
    val accent = Color.rgb(99, 102, 241)
    val highlight = Color.rgb(129, 140, 248)
    val text = Color.rgb(230, 231, 236)
    val muted = Color.rgb(139, 141, 156)
    val green = Color.rgb(64, 206, 136)
    val red = Color.rgb(255, 122, 128)
    private val font: Typeface = context.resources.getFont(R.font.inter)

    fun dp(value: Int) = (value * context.resources.displayMetrics.density).toInt()

    fun white(alpha: Int) = Color.argb(alpha, 255, 255, 255)

    fun wide(top: Int = 0) = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(top) }

    fun share(left: Int = 0) = LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { leftMargin = dp(left) }

    private fun shape(fill: Int, radius: Int, edge: Int = 0) = GradientDrawable().apply {
        setColor(fill)
        cornerRadius = dp(radius).toFloat()
        if (edge != 0) setStroke(dp(1), edge)
    }

    /** The window's dark fade. */
    fun background() = GradientDrawable(
        GradientDrawable.Orientation.TOP_BOTTOM,
        intArrayOf(Color.rgb(19, 20, 27), Color.rgb(13, 14, 18), Color.rgb(13, 14, 19)),
    )

    /** The sidebar's tint, violet to teal, laid along the bottom bar. */
    fun side() = GradientDrawable(
        GradientDrawable.Orientation.LEFT_RIGHT,
        intArrayOf(Color.rgb(55, 52, 88), Color.rgb(36, 36, 52), Color.rgb(27, 29, 35), Color.rgb(26, 43, 46)),
    )

    /** A glass panel. */
    fun card() = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        background = GradientDrawable(
            GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(white(24), white(10))
        ).apply {
            cornerRadius = dp(16).toFloat()
            setStroke(dp(1), white(34))
        }
        setPadding(dp(14), dp(14), dp(14), dp(14))
    }

    fun label(words: String, size: Float = 14f, colour: Int = text) = TextView(context).apply {
        this.text = words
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
            setTextColor(Color.WHITE)
            setTypeface(font, Typeface.BOLD)
        }
        val fill = if (primary) shape(accent, 8, white(50)) else shape(white(22), 8, white(34))
        background = RippleDrawable(ColorStateList.valueOf(white(60)), fill, null)
        minHeight = dp(44)
        setPadding(dp(14), dp(8), dp(14), dp(8))
        setOnClickListener { press() }
    }

    fun input(hint: String, value: String = "", change: (String) -> Unit = {}) = EditText(context).apply {
        setText(value)
        this.hint = hint
        textSize = 14f
        typeface = font
        setTextColor(this@Look.text)
        setHintTextColor(muted)
        setSingleLine()
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
        background = shape(Color.argb(80, 0, 0, 0), 8, white(34))
        setPadding(dp(12), dp(10), dp(12), dp(10))
        addTextChangedListener(object : android.text.TextWatcher {
            override fun afterTextChanged(s: android.text.Editable) = change(s.toString())
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
            override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
        })
    }

    fun tick(words: String, on: Boolean, change: (Boolean) -> Unit) = CheckBox(context).apply {
        text = words
        textSize = 14f
        typeface = font
        setTextColor(this@Look.text)
        isChecked = on
        buttonTintList = ColorStateList.valueOf(highlight)
        setOnCheckedChangeListener { _, checked -> change(checked) }
    }

    /** A drop-down box. */
    fun <T> choice(values: List<T>, now: T, name: (T) -> String, pick: (T) -> Unit): TextView {
        val box = button(name(now) + "  ▾") {}
        box.setOnClickListener {
            AlertDialog.Builder(context)
                .setItems(values.map(name).toTypedArray()) { _, index ->
                    box.text = name(values[index]) + "  ▾"
                    pick(values[index])
                }.show()
        }
        return box
    }

    /** A drop-down of numbers which also takes one typed in. */
    fun number(values: List<Int>, now: Int, most: Int, unit: String, name: (Int) -> String, pick: (Int) -> Unit): TextView {
        val box = button(name(now) + "  ▾") {}
        fun take(value: Int) {
            box.text = name(value) + "  ▾"
            pick(value)
        }
        box.setOnClickListener {
            val names = values.map(name) + "Custom…"
            AlertDialog.Builder(context).setItems(names.toTypedArray()) { _, index ->
                if (index < values.size) {
                    take(values[index])
                } else {
                    val typed = EditText(context).apply {
                        inputType = InputType.TYPE_CLASS_NUMBER
                        hint = unit
                    }
                    AlertDialog.Builder(context).setTitle("Custom ($unit)").setView(typed)
                        .setPositiveButton("OK") { _, _ ->
                            typed.text.toString().toIntOrNull()?.takeIf { it in 1..most }?.let(::take)
                        }
                        .setNegativeButton("Cancel", null).show()
                }
            }.show()
        }
        return box
    }

    /** A name on the left and its control on the right. */
    fun row(name: String, control: View) = LinearLayout(context).apply {
        gravity = Gravity.CENTER_VERTICAL
        addView(label(name), LinearLayout.LayoutParams(dp(104), WRAP_CONTENT))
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
                paint.color = Color.rgb(64, 206, 136)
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
