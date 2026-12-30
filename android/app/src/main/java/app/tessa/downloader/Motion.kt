package app.tessa.downloader

import android.animation.AnimatorListenerAdapter
import android.animation.ObjectAnimator
import android.animation.PropertyValuesHolder
import android.animation.StateListAnimator
import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.view.animation.DecelerateInterpolator
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.sin

/** The app's animations. Android's own setting for turning them off is followed. */
object Motion {
    /** A page or panel rises into place. */
    fun enter(view: View, delay: Long = 0) {
        view.alpha = 0f
        view.translationY = 24 * view.resources.displayMetrics.density
        view.animate().alpha(1f).translationY(0f).setStartDelay(delay).setDuration(260)
            .setInterpolator(DecelerateInterpolator()).start()
    }

    /** A button gives a little under the finger. */
    fun press(view: View) {
        fun scale(to: Float) = ObjectAnimator.ofPropertyValuesHolder(
            view,
            PropertyValuesHolder.ofFloat(View.SCALE_X, to),
            PropertyValuesHolder.ofFloat(View.SCALE_Y, to),
        ).setDuration(90)
        view.stateListAnimator = StateListAnimator().apply {
            addState(intArrayOf(android.R.attr.state_pressed), scale(0.95f))
            addState(intArrayOf(), scale(1f))
        }
    }

    /**
     * A download's icon arcs from [from] to [to], as on the PC, and [landed] runs when it
     * arrives. Both places are measured inside [window].
     */
    fun fly(window: ViewGroup, from: FloatArray, to: FloatArray, colour: Int, landed: () -> Unit) {
        if (!ValueAnimator.areAnimatorsEnabled()) return landed()
        val flight = Flight(from, to, window.resources.displayMetrics.density, colour)
        flight.setBounds(0, 0, window.width, window.height)
        window.overlay.add(flight)
        ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 700
            addUpdateListener {
                flight.done = it.animatedValue as Float
                flight.invalidateSelf()
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: android.animation.Animator) {
                    window.overlay.remove(flight)
                    landed()
                }
            })
        }.start()
    }

    private class Flight(val from: FloatArray, val to: FloatArray, val dp: Float, val colour: Int) : Drawable() {
        var done = 0f
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

        /** Slow to leave and to land, on a path that bows upwards. */
        private fun at(time: Float): Pair<Float, Float> {
            val t = time * time * (3 - 2 * time)
            val bow = sin(t * PI).toFloat() * 110 * dp
            return (from[0] + (to[0] - from[0]) * t) to (from[1] + (to[1] - from[1]) * t - bow)
        }

        override fun draw(canvas: Canvas) {
            paint.style = Paint.Style.FILL
            // A short trail, fading behind it.
            for (step in 5 downTo 1) {
                val (x, y) = at(max(done - step * 0.04f, 0f))
                paint.color = (colour and 0x00FFFFFF) or ((128 - step * 20) shl 24)
                canvas.drawCircle(x, y, (14 - step * 1.7f) * dp, paint)
            }
            val (x, y) = at(done)
            paint.color = colour
            canvas.drawCircle(x, y, 17 * dp, paint)
            // Dark, as white is hard to see on the logo's green.
            paint.color = Color.rgb(14, 22, 8)
            paint.strokeWidth = 2.4f * dp
            paint.strokeCap = Paint.Cap.ROUND
            fun line(a: Float, b: Float, c: Float, d: Float) =
                canvas.drawLine(x + a * dp, y + b * dp, x + c * dp, y + d * dp, paint)
            line(0f, -7f, 0f, 4f)
            line(-5f, -1f, 0f, 4f)
            line(5f, -1f, 0f, 4f)
            line(-6f, 8f, 6f, 8f)
        }

        override fun setAlpha(alpha: Int) = Unit
        override fun setColorFilter(filter: ColorFilter?) = Unit
        @Deprecated("Deprecated in Java")
        override fun getOpacity() = PixelFormat.TRANSLUCENT
    }

    /**
     * A progress bar with a little figure running along it while the download goes, and a tick
     * which draws itself when it is done.
     */
    class Bar(context: Context) : View(context) {
        private val dp = resources.displayMetrics.density
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val area = RectF()
        private var shown = 0f
        private var target = 0f
        private var active = false
        private var finished = false
        private var finishedAt = 0L
        private var seen = false
        private var colour = Color.GRAY

        fun set(percent: Int, running: Boolean, done: Boolean, colour: Int) {
            target = percent / 100f
            active = running
            // Only one that finishes on screen draws its tick; older ones are already ticked.
            if (done && !finished) finishedAt = if (seen) SystemClock.uptimeMillis() else 0
            finished = done
            if (!seen) shown = target
            seen = true
            this.colour = colour
            invalidate()
        }

        override fun onMeasure(width: Int, height: Int) =
            setMeasuredDimension(MeasureSpec.getSize(width), (26 * dp).toInt())

        override fun onDraw(canvas: Canvas) {
            val moving = ValueAnimator.areAnimatorsEnabled()
            // Eases towards the newest number instead of jumping to it.
            shown = if (moving && abs(target - shown) > 0.002f) shown + (target - shown) * 0.12f else target
            val tick = if (finished) 26 * dp else 0f
            val left = if (layoutDirection == LAYOUT_DIRECTION_RTL) tick else 0f
            val right = width - if (layoutDirection == LAYOUT_DIRECTION_RTL) 0f else tick
            val top = height - 6 * dp
            paint.style = Paint.Style.FILL
            paint.color = Color.argb(30, 255, 255, 255)
            area.set(left, top, right, height.toFloat())
            canvas.drawRoundRect(area, 3 * dp, 3 * dp, paint)
            paint.color = colour
            area.right = left + (right - left) * shown
            canvas.drawRoundRect(area, 3 * dp, 3 * dp, paint)
            val since = SystemClock.uptimeMillis() - finishedAt
            if (finished) drawTick(canvas, if (moving) (since / 600f).coerceAtMost(1f) else 1f)
            if (active && moving) drawRunner(canvas, left + ((right - left) * shown).coerceIn(12 * dp, right - left - 8 * dp), top)
            // Keeps drawing only while something moves.
            if (moving && (active || shown != target || finished && since < 600)) postInvalidateOnAnimation()
        }

        private fun drawTick(canvas: Canvas, part: Float) {
            val x = if (layoutDirection == LAYOUT_DIRECTION_RTL) 11 * dp else width - 11 * dp
            val y = height - 11 * dp
            paint.color = colour
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = 2 * dp
            paint.strokeCap = Paint.Cap.ROUND
            // The ring first, then the mark.
            canvas.drawArc(x - 10 * dp, y - 10 * dp, x + 10 * dp, y + 10 * dp, -90f, 360 * (part * 2).coerceAtMost(1f), false, paint)
            val mark = (part * 2 - 1).coerceIn(0f, 1f)
            if (mark <= 0) return
            val short = (mark * 2).coerceAtMost(1f)
            canvas.drawLine(x - 4 * dp, y, x - 4 * dp + 3 * dp * short, y + 3 * dp * short, paint)
            val long = (mark * 2 - 1).coerceIn(0f, 1f)
            if (long > 0) canvas.drawLine(x - dp, y + 3 * dp, x - dp + 6 * dp * long, y + 3 * dp - 6 * dp * long, paint)
        }

        /** The same figure as on the PC. */
        private fun drawRunner(canvas: Canvas, x: Float, ground: Float) {
            val stride = (SystemClock.uptimeMillis() / 1000.0 * 11 % (2 * PI)).toFloat()
            paint.color = colour
            paint.strokeWidth = 1.8f * dp
            paint.strokeCap = Paint.Cap.ROUND
            fun line(ax: Float, ay: Float, bx: Float, by: Float) = canvas.drawLine(ax, ay, bx, by, paint)
            val hipY = ground - (7 + abs(cos(stride)) * 1.2f) * dp
            val shoulderX = x + 2.5f * dp
            val shoulderY = hipY - 5.5f * dp
            paint.style = Paint.Style.FILL
            canvas.drawCircle(shoulderX + 1.5f * dp, shoulderY - 3.2f * dp, 2.6f * dp, paint)
            line(x, hipY, shoulderX, shoulderY)
            // Each limb: an angle forwards from straight down, then its far end.
            for (side in floatArrayOf(0f, PI.toFloat())) {
                val step = stride + side
                val thigh = 0.9f * sin(step)
                val kneeX = x + sin(thigh) * 4 * dp
                val kneeY = hipY + cos(thigh) * 4 * dp
                val shin = thigh - 0.3f - 1.1f * max(cos(step), 0f)
                line(x, hipY, kneeX, kneeY)
                line(kneeX, kneeY, kneeX + sin(shin) * 4 * dp, kneeY + cos(shin) * 4 * dp)
                val upper = -0.9f * sin(step)
                val elbowX = shoulderX + sin(upper) * 3.5f * dp
                val elbowY = shoulderY + cos(upper) * 3.5f * dp
                line(shoulderX, shoulderY, elbowX, elbowY)
                line(elbowX, elbowY, elbowX + sin(upper + 1.4f) * 3 * dp, elbowY + cos(upper + 1.4f) * 3 * dp)
            }
            // Lines of speed behind.
            paint.alpha = 115
            paint.strokeWidth = dp
            for ((up, length) in listOf(11f to 5f, 6f to 7f)) {
                val end = x - (8 - sin(stride * 2 + up) * 1.5f) * dp
                line(end - length * dp, ground - up * dp, end, ground - up * dp)
            }
            paint.alpha = 255
        }
    }
}
