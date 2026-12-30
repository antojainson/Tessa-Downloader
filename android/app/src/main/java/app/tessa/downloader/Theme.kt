package app.tessa.downloader

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.LinearGradient
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.Shader
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable

/** A flat rounded box with a thin edge, as the PC app draws its panels, boxes and buttons. */
fun panel(radius: Float, fill: Int, line: Int, width: Int) = GradientDrawable().apply {
    cornerRadius = radius
    setColor(fill)
    setStroke(width, line)
}

/** The PC app's window: a near-black fade with three faint lights in it. */
class Backdrop : Drawable() {
    private val paint = Paint()
    private var fade: Shader? = null
    private var lights = listOf<Shader>()

    override fun onBoundsChange(bounds: android.graphics.Rect) {
        val w = bounds.width().toFloat()
        val h = bounds.height().toFloat()
        fade = LinearGradient(
            0f, 0f, 0f, h,
            intArrayOf(Color.rgb(19, 20, 27), Color.rgb(14, 15, 20), Color.rgb(13, 14, 18), Color.rgb(13, 14, 19)),
            floatArrayOf(0f, 0.22f, 0.6f, 1f), Shader.TileMode.CLAMP,
        )
        // A phone is narrow, so the lights are sized by its height.
        fun light(x: Float, y: Float, size: Float, colour: Int) = RadialGradient(
            x * w, y * h, maxOf(size * h, 1f), colour, colour and 0x00FFFFFF, Shader.TileMode.CLAMP,
        )
        lights = listOf(
            light(0.92f, 0.05f, 0.45f, Color.argb(34, 99, 102, 241)),
            light(0.08f, 0.95f, 0.4f, Color.argb(26, 20, 180, 170)),
            light(0.55f, 0.62f, 0.35f, Color.argb(22, 90, 90, 190)),
        )
    }

    override fun draw(canvas: Canvas) {
        for (shader in listOfNotNull(fade) + lights) {
            paint.shader = shader
            canvas.drawRect(bounds, paint)
        }
    }

    override fun setAlpha(alpha: Int) = Unit
    override fun setColorFilter(filter: ColorFilter?) = Unit
    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.OPAQUE

    private class Paint : android.graphics.Paint(ANTI_ALIAS_FLAG)
}
