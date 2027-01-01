package app.tessa.downloader

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews

/** The home screen widget: paste a copied link into the app, or see the downloads. */
class Widget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        Words.load(context, Settings.load(context).language)
        val views = RemoteViews(context.packageName, R.layout.widget)
        fun button(id: Int, words: String, action: String) {
            views.setTextViewText(id, Words.tr(words))
            val intent = Intent(context, MainActivity::class.java).setAction(action)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            views.setOnClickPendingIntent(
                id, PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
            )
        }
        button(R.id.widget_paste, "Paste", PASTE)
        button(R.id.widget_list, "Downloads", LIST)
        manager.updateAppWidget(ids, views)
    }

    companion object {
        const val PASTE = "app.tessa.downloader.PASTE"
        const val LIST = "app.tessa.downloader.DOWNLOADS"

        /** Writes the buttons again, after the language changes. */
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, Widget::class.java))
            if (ids.isNotEmpty()) Widget().onUpdate(context, manager, ids)
        }
    }
}
