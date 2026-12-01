package today.vab.neurodoceditor.ui

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue

/*
 * Строковые операции аппаратной клавиатуры — те же, что Ctrl+D и Ctrl+Shift+↑/↓ на
 * Windows и Linux. В отличие от RichEdit и GtkTextBuffer, здесь текст хранится как на
 * диске, и в файле с CRLF перед каждым '\n' стоит '\r'. Поэтому строка — это её
 * содержимое без перевода, а переводы остаются на своих местах: меняются местами только
 * содержимые строк, и стиль файла не ломается, даже смешанный.
 */

/** Строка вокруг каретки: начало, конец содержимого (без "\r\n" или "\n") и колонка каретки. */
private class Line(val start: Int, val end: Int, val column: Int)

/** Строка, в которой стоит каретка — активный конец выделения, как на Linux. */
private fun lineAt(text: String, position: Int): Line {
    val caret = position.coerceIn(0, text.length)
    val start = if (caret == 0) 0 else text.lastIndexOf('\n', caret - 1) + 1
    val end = contentEnd(text, start)
    return Line(start, end, (caret - start).coerceIn(0, end - start))
}

/** Конец содержимого строки, начинающейся в [start]: перевод строки в него не входит. */
private fun contentEnd(text: String, start: Int): Int {
    val newline = text.indexOf('\n', start)
    if (newline < 0) return text.length
    return if (newline > start && text[newline - 1] == '\r') newline - 1 else newline
}

/** Перевод строки, которым вставляется новая: тот, что у самой строки, иначе — стиль файла. */
private fun newlineAfter(text: String, line: Line): String = when {
    line.end < text.length -> if (text[line.end] == '\r') "\r\n" else "\n"
    text.contains("\r\n") -> "\r\n"
    else -> "\n"
}

/** Ctrl+D: дублирует текущую строку ниже; каретка переходит в дубль на ту же колонку. */
fun duplicateLine(value: TextFieldValue): TextFieldValue {
    val text = value.text
    val line = lineAt(text, value.selection.end)
    val content = text.substring(line.start, line.end)
    val newline = newlineAfter(text, line)
    val caret = line.end + newline.length + line.column
    return TextFieldValue(
        text.substring(0, line.end) + newline + content + text.substring(line.end),
        TextRange(caret),
    )
}

/**
 * Ctrl+Shift+↑/↓: меняет текущую строку местами с соседней; каретка едет вместе со строкой.
 * Первую строку выше поднимать некуда — тогда null. Последняя опускается вставкой пустой
 * строки перед ней.
 */
fun moveLine(value: TextFieldValue, down: Boolean): TextFieldValue? {
    val text = value.text
    val line = lineAt(text, value.selection.end)
    val current = text.substring(line.start, line.end)
    if (!down) {
        if (line.start == 0) return null
        val prevStart = text.lastIndexOf('\n', line.start - 2) + 1
        val prevEnd = contentEnd(text, prevStart)
        val previous = text.substring(prevStart, prevEnd)
        val separator = text.substring(prevEnd, line.start)
        return TextFieldValue(
            text.substring(0, prevStart) + current + separator + previous + text.substring(line.end),
            TextRange(prevStart + line.column),
        )
    }
    if (line.end == text.length) {
        // последняя строка: опускается пустой строкой перед ней
        val newline = newlineAfter(text, line)
        return TextFieldValue(
            text.substring(0, line.start) + newline + text.substring(line.start),
            TextRange(line.start + newline.length + line.column),
        )
    }
    val nextStart = text.indexOf('\n', line.end) + 1
    val nextEnd = contentEnd(text, nextStart)
    val next = text.substring(nextStart, nextEnd)
    val separator = text.substring(line.end, nextStart)
    return TextFieldValue(
        text.substring(0, line.start) + next + separator + current + text.substring(nextEnd),
        TextRange(line.start + next.length + separator.length + line.column),
    )
}
