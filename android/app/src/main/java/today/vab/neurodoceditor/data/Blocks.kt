package today.vab.neurodoceditor.data

/** Готовое встраивание: диапазон ссылки, что встаёт на её место ("\n") и удаляемый файл с его текстом. */
data class InlinePlan(val start: Int, val end: Int, val text: String, val target: String, val content: String)

/** Готовый вынос: диапазон блока, ссылка на его место и текст нового файла. */
data class ExtractPlan(val start: Int, val end: Int, val link: String, val fileText: String)

/** Итог проверки: можно — вот что делать, нельзя — почему (заголовок и пояснение). */
sealed interface Planned<out T> {
    data class Ready<T>(val plan: T) : Planned<T>
    data class Refused(val title: String, val subtitle: String) : Planned<Nothing> {
        val message: String get() = "$title. $subtitle"
    }
}

/**
 * Перенос текста между файлами: «Встроить» заменяет ссылку содержимым её файла и
 * удаляет файл, «Вынести» уносит выделенный блок в новый файл и оставляет на его месте
 * ссылку. Чистые функции — модель отдаёт текст, получает готовые куски обратно.
 * Повторяют linux/src/domain/blocks.rs и Services/Blocks.cs Windows-версии.
 */
object Blocks {
    /** Длинную первую строку блока текст ссылки берёт не целиком, а первыми словами. */
    private const val ANCHOR_MAX_CHARS = 60
    private const val ANCHOR_MAX_WORDS = 6

    /** Слова якоря делят пробелы и "]" — в тексте ссылки его быть не может. */
    private val WORD_SEPARATOR = Regex("""[\s\]]+""")

    private val NOT_HERE = Planned.Refused(
        "Здесь ссылок не бывает",
        "Ссылки читаются только из root и файлов ${NeurodocCatalog.CONTENT_DIR}",
    )

    /**
     * Переписывает пути в ссылках текста, который переезжает из файла [fromId] в файл
     * [toId]: путь в ссылке считается от файла, где она написана, и из root в _content
     * (или обратно) он без пересчёта увёл бы не туда. UUID и веб-адреса от папки не
     * зависят и остаются как написаны; не разобравшийся путь — тоже: он и был битым.
     */
    fun rebaseLinks(text: String, fromId: String, toId: String): String {
        val toDir = NeurodocCatalog.dirOf(toId)
        if (NeurodocCatalog.dirOf(fromId).equals(toDir, ignoreCase = true)) return text
        return NeurodocCatalog.LINK_REGEX.replace(text) { m ->
            val raw = m.groupValues[2]
            val id = if (NeurodocCatalog.isWebTarget(raw) || NeurodocCatalog.isUuid(raw)) null
            else NeurodocCatalog.tryResolveLink(fromId, raw)
            if (id == null) m.value
            else "[${m.groupValues[1]}](${NeurodocCatalog.makeRelativeTarget(toDir, id)})"
        }
    }

    /**
     * Что встаёт на место ссылки: текст файла без пустых строк по краям. Перевод строки в
     * конце файла на месте ссылки внутри строки порвал бы её. Переводы — "\n".
     */
    fun inlineText(fileText: String): String =
        fileText.replace("\r\n", "\n").replace('\r', '\n').trim('\n')

    /**
     * Границы выносимого блока: выделение без переводов строк по краям — они остаются на
     * месте, иначе ссылка склеила бы соседние строки. null, если выносить нечего.
     */
    fun blockRange(text: String, from: Int, to: Int): IntRange? {
        var start = from.coerceIn(0, text.length)
        var end = to.coerceIn(start, text.length)
        while (start < end && (text[start] == '\r' || text[start] == '\n')) start++
        while (end > start && (text[end - 1] == '\r' || text[end - 1] == '\n')) end--
        return if (text.substring(start, end).isBlank()) null else start until end
    }

    /**
     * Текст ссылки на вынесенный блок — его первая непустая строка: короткая целиком,
     * длинная — первыми словами с многоточием. Разметка заголовка и пункта списка в него
     * не идёт, ссылки внутри строки — своим текстом. Пустая строка значит пустой якорь:
     * такая ссылка показывает заголовок файла.
     */
    fun extractAnchor(block: String): String {
        var line = block.lines().map { it.trim() }.firstOrNull { it.isNotEmpty() } ?: ""
        line = NeurodocCatalog.LINK_REGEX.replace(line, "$1").trimStart('#').trimStart()
        for (bullet in listOf("- ", "* ", "+ ", "> ")) {
            if (line.startsWith(bullet)) {
                line = line.removePrefix(bullet).trimStart()
                break
            }
        }
        val words = line.split(WORD_SEPARATOR).filter { it.isNotEmpty() }
        var anchor = ""
        var cut = false
        for ((i, word) in words.withIndex()) {
            val longer = anchor.length + 1 + word.length
            if (i == ANCHOR_MAX_WORDS || (i > 0 && longer > ANCHOR_MAX_CHARS)) {
                cut = true
                break
            }
            anchor = if (i == 0) word else "$anchor $word"
        }
        // короткую строку берём целиком, сколько бы в ней ни было слов
        if (cut && line.length <= ANCHOR_MAX_CHARS) {
            anchor = words.joinToString(" ")
            cut = false
        }
        if (anchor.length > ANCHOR_MAX_CHARS) {
            anchor = anchor.take(ANCHOR_MAX_CHARS)
            cut = true
        }
        anchor = anchor.trimEnd(':', ',', ';', '.', ' ', '—', '-')
        return if (cut && anchor.isNotEmpty()) "$anchor…" else anchor
    }

    /**
     * Встроить файл по ссылке под кареткой. [text] — текст редактора файла [sourceId]:
     * ссылки в нём считаются по нему самому, он новее сохранённого.
     */
    fun planInline(catalog: NeurodocCatalog, sourceId: String, text: String, caret: Int): Planned<InlinePlan> {
        if (!NeurodocCatalog.isNeurodocFile(sourceId)) return NOT_HERE
        val links = NeurodocCatalog.LINK_REGEX.findAll(text).mapNotNull { m ->
            NeurodocCatalog.tryResolveLink(sourceId, m.groupValues[2])?.let { Triple(m.range.first, m.range.last + 1, it) }
        }.toList()
        val link = links.firstOrNull { caret >= it.first && caret <= it.second }
            ?: return Planned.Refused("Курсор не на ссылке", "Поставьте каретку на ссылку на файл")
        val target = link.third
        if (!NeurodocCatalog.isUuid(target)) {
            return Planned.Refused(
                "Этот файл не встраивается",
                "Встроить можно только файл из ${NeurodocCatalog.CONTENT_DIR}",
            )
        }
        if (target.equals(sourceId, ignoreCase = true)) {
            return Planned.Refused("Ссылка на этот же файл", "Файл нельзя встроить в самого себя")
        }
        if (!catalog.exists(target)) return Planned.Refused("Файла по ссылке нет", "Ссылка битая — встраивать нечего")
        val count = links.count { it.third.equals(target, ignoreCase = true) } + catalog.countLinksTo(target, sourceId)
        if (count > 1) {
            return Planned.Refused(
                "На файл ведёт ссылок: $count",
                "Встроить можно только файл с единственной ссылкой на него",
            )
        }
        val content = catalog.readFile(target)
        val inserted = rebaseLinks(inlineText(content), target, sourceId)
        return Planned.Ready(InlinePlan(link.first, link.second, inserted, target, content))
    }

    /** Вынести выделение [from]..[to] в новый файл [newId]. */
    fun planExtract(sourceId: String, text: String, from: Int, to: Int, newId: String): Planned<ExtractPlan> {
        if (!NeurodocCatalog.isNeurodocFile(sourceId)) return NOT_HERE
        val range = blockRange(text, minOf(from, to), maxOf(from, to))
            ?: return Planned.Refused("Ничего не выделено", "Выделите блок текста, который уйдёт в новый файл")
        val start = range.first
        val end = range.last + 1
        // режет — значит задевает запись [текст](цель), но не целиком; голый адрес не в счёт
        val cuts = NeurodocCatalog.LINK_REGEX.findAll(text).any { m ->
            val linkEnd = m.range.last + 1
            start < linkEnd && end > m.range.first && (m.range.first < start || linkEnd > end)
        }
        if (cuts) return Planned.Refused("Выделение режет ссылку", "Выделите ссылку целиком или не задевайте её")
        val block = text.substring(start, end).replace("\r\n", "\n").replace('\r', '\n')
        return Planned.Ready(
            ExtractPlan(start, end, "[${extractAnchor(block)}]($newId)", rebaseLinks(block, sourceId, newId) + "\n"),
        )
    }
}
