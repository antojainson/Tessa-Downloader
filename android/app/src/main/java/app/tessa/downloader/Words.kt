package app.tessa.downloader

import android.content.Context
import java.util.Locale

/**
 * The app's text in the chosen language. assets/lang has one file for each, with the same text on
 * the same line as in en.txt, which is what the code asks for.
 */
object Words {
    /** Each language's code, and its name as its own readers write it. */
    val LANGUAGES = listOf(
        "en" to "English", "ta" to "தமிழ்", "hi" to "हिन्दी", "te" to "తెలుగు", "ml" to "മലയാളം",
        "kn" to "ಕನ್ನಡ", "bn" to "বাংলা", "es" to "Español", "fr" to "Français", "de" to "Deutsch",
        "pt" to "Português", "ru" to "Русский", "ar" to "العربية", "zh" to "中文", "ja" to "日本語",
        "id" to "Bahasa Indonesia",
    )

    @Volatile private var table = mapOf<String, String>()
    var code = "en"
        private set

    /** [chosen] is a language's code, or empty to follow the phone. */
    fun load(context: Context, chosen: String) {
        // Android still gives Indonesian its old code.
        val phone = Locale.getDefault().language.let { if (it == "in") "id" else it }
        code = chosen.ifEmpty { phone }.takeIf { wanted -> LANGUAGES.any { it.first == wanted } } ?: "en"
        fun lines(of: String) = context.assets.open("lang/$of.txt").bufferedReader().use { it.readLines() }
        table = if (code == "en") mapOf() else lines("en").zip(lines(code)).toMap()
    }

    fun name() = LANGUAGES.first { it.first == code }.second

    /** [english] in the chosen language, with each {} filled in turn. Unknown text stays as it is. */
    fun tr(english: String, vararg values: Any): String {
        var text = table[english] ?: english
        for (value in values) text = text.replaceFirst("{}", value.toString())
        return text
    }
}
