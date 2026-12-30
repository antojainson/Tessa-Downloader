package app.tessa.downloader

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.LinearGradient
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.drawable.Drawable

private fun alpha(colour: Int, alpha: Int) = (colour and 0x00FFFFFF) or (alpha shl 24)

/**
 * A pane of liquid glass: a clear tinted body, a sheen across the top and a rim which catches
 * the light at two opposite corners.
 */
class Glass(
    private val radius: Float,
    private val rim: Float,
    private val tint: Int = Color.WHITE,
    private val top: Int = 34,
    private val bottom: Int = 14,
) : Drawable() {
    private val body = Paint(Paint.ANTI_ALIAS_FLAG)
    private val sheen = Paint(Paint.ANTI_ALIAS_FLAG)
    private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = rim
    }
    private val area = RectF()

    private fun corner() = minOf(radius, area.height() / 2)

    override fun onBoundsChange(bounds: android.graphics.Rect) {
        area.set(bounds)
        area.inset(rim / 2, rim / 2)
        body.shader = LinearGradient(
            area.left, area.top, area.left, area.bottom,
            alpha(tint, top), alpha(tint, bottom), Shader.TileMode.CLAMP,
        )
        sheen.shader = LinearGradient(
            0f, area.top, 0f, area.top + minOf(area.height() * 0.45f, radius * 2.2f),
            alpha(Color.WHITE, 30), alpha(Color.WHITE, 0), Shader.TileMode.CLAMP,
        )
        edge.shader = LinearGradient(
            area.left, area.top, area.right, area.bottom,
            intArrayOf(
                alpha(Color.WHITE, 150), alpha(Color.WHITE, 34), alpha(Color.WHITE, 16), alpha(Color.WHITE, 90),
            ),
            floatArrayOf(0f, 0.3f, 0.7f, 1f), Shader.TileMode.CLAMP,
        )
    }

    override fun draw(canvas: Canvas) {
        val round = corner()
        canvas.drawRoundRect(area, round, round, body)
        canvas.drawRoundRect(area, round, round, sheen)
        canvas.drawRoundRect(area, round, round, edge)
    }

    override fun getOutline(outline: Outline) {
        outline.setRoundRect(bounds, minOf(radius, bounds.height() / 2f))
    }

    override fun setAlpha(alpha: Int) = Unit
    override fun setColorFilter(filter: ColorFilter?) = Unit
    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
}

/** The dark window with soft pools of colour, which the glass lets through. */
class Liquid : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var pools = listOf<Shader>()

    override fun onBoundsChange(bounds: android.graphics.Rect) {
        val w = bounds.width().toFloat()
        val h = bounds.height().toFloat()
        fun pool(x: Float, y: Float, size: Float, colour: Int, strength: Int) = RadialGradient(
            x * w, y * h, maxOf(size * w, 1f), alpha(colour, strength), alpha(colour, 0), Shader.TileMode.CLAMP,
        )
        pools = listOf(
            pool(0.05f, 0.08f, 0.95f, Color.rgb(99, 102, 241), 170),
            pool(1.05f, 0.36f, 0.85f, Color.rgb(34, 190, 190), 120),
            pool(0.0f, 0.68f, 0.9f, Color.rgb(176, 82, 222), 110),
            pool(0.9f, 0.98f, 0.9f, Color.rgb(126, 186, 58), 105),
        )
    }

    override fun draw(canvas: Canvas) {
        paint.shader = null
        paint.color = Color.rgb(13, 14, 20)
        canvas.drawRect(bounds, paint)
        paint.color = Color.BLACK
        for (pool in pools) {
            paint.shader = pool
            canvas.drawRect(bounds, paint)
        }
    }

    override fun setAlpha(alpha: Int) = Unit
    override fun setColorFilter(filter: ColorFilter?) = Unit
    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.OPAQUE
}
