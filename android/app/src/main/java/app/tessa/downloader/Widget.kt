package app.tessa.downloader

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews

/** The home screen widget: open the app, paste a copied link, see the downloads or clear the list. */
class Widget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        Words.load(context, Settings.load(context).language)
        val views = RemoteViews(context.packageName, R.layout.widget)
        fun button(id: Int, words: String, action: String) {
            views.setContentDescription(id, Words.tr(words))
            val intent = Intent(context, MainActivity::class.java).setAction(action)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            views.setOnClickPendingIntent(
                id, PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
            )
        }
        button(R.id.widget_open, "Tessa Downloader", Intent.ACTION_MAIN)
        button(R.id.widget_paste, "Paste", PASTE)
        button(R.id.widget_list, "Downloads", LIST)
        button(R.id.widget_clear, "Clear download list", CLEAR)
        manager.updateAppWidget(ids, views)
    }

    companion object {
        const val PASTE = "app.tessa.downloader.PASTE"
        const val LIST = "app.tessa.downloader.DOWNLOADS"
        const val CLEAR = "app.tessa.downloader.CLEAR"

        /** Writes the buttons again, after the language changes. */
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, Widget::class.java))
            if (ids.isNotEmpty()) Widget().onUpdate(context, manager, ids)
        }
    }
}
