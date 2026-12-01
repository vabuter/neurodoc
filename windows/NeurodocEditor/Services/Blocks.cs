using System.Text.RegularExpressions;

namespace NeurodocEditor.Services;

/// <summary>Почему встроить файл по ссылке нельзя.</summary>
public enum InlineProblem
{
    /// <summary>Текущий файл не neurodoc: ссылок в нём не бывает.</summary>
    NotHere,
    NoLink,
    /// <summary>Ссылка ведёт на root или на файл в собственном формате.</summary>
    NotContent,
    Missing,
    SelfLink,
    /// <summary>На файл ведёт больше одной ссылки — встроив его в одно место, остальные бы порвали.</summary>
    Shared,
}

/// <summary>Почему вынести выделение нельзя.</summary>
public enum ExtractProblem
{
    NotHere,
    Empty,
    /// <summary>Выделение режет ссылку: половина уехала бы в новый файл, половина осталась.</summary>
    CutsLink,
}

/// <summary>
/// Готовое встраивание: диапазон ссылки в тексте редактора, что встаёт на её место
/// (переводы строк — "\n") и файл, который после этого удаляется, — с текстом для отката.
/// </summary>
public record InlinePlan(int Start, int End, string Text, string Target, string Content);

/// <summary>Готовый вынос: диапазон блока, ссылка на его место и текст нового файла.</summary>
public record ExtractPlan(int Start, int End, string Link, string FileText);

/// <summary>
/// Перенос текста между файлами: «Встроить» (Ctrl+P) заменяет ссылку содержимым её файла
/// и удаляет файл, «Вынести» (Ctrl+Shift+P) уносит выделенный блок в новый файл и
/// оставляет на его месте ссылку. Чистые функции — окно отдаёт текст, получает готовые
/// куски обратно. Повторяют linux/src/domain/blocks.rs и data/Blocks.kt на Android.
/// </summary>
public static class Blocks
{
    /// <summary>Длинную первую строку блока текст ссылки берёт не целиком, а первыми словами.</summary>
    private const int AnchorMaxChars = 60;
    private const int AnchorMaxWords = 6;

    /// <summary>Слова якоря делят пробелы и "]" — в тексте ссылки его быть не может.</summary>
    private static readonly Regex WordSeparator = new(@"[\s\]]+", RegexOptions.Compiled);

    /// <summary>
    /// Переписывает пути в ссылках текста, который переезжает из файла
    /// <paramref name="fromId"/> в файл <paramref name="toId"/>: путь в ссылке считается от
    /// файла, где она написана, и из root в _content (или обратно) он без пересчёта увёл
    /// бы не туда. UUID и веб-адреса от папки не зависят и остаются как написаны;
    /// не разобравшийся путь — тоже: он и был битым.
    /// </summary>
    public static string RebaseLinks(string text, string fromId, string toId)
    {
        var toDir = NeurodocCatalog.DirOf(toId);
        if (string.Equals(NeurodocCatalog.DirOf(fromId), toDir, StringComparison.OrdinalIgnoreCase))
            return text;
        return NeurodocCatalog.LinkRegex.Replace(text, m =>
        {
            var raw = m.Groups[2].Value;
            if (NeurodocCatalog.IsWebTarget(raw) || NeurodocCatalog.IsUuid(raw)) return m.Value;
            return NeurodocCatalog.TryResolveLink(fromId, raw, out var id)
                ? "[" + m.Groups[1].Value + "](" + NeurodocCatalog.MakeRelativeTarget(toDir, id) + ")"
                : m.Value;
        });
    }

    /// <summary>
    /// Что встаёт на место ссылки: текст файла без пустых строк по краям. Перевод строки в
    /// конце файла на месте ссылки внутри строки порвал бы её. Переводы — "\n".
    /// </summary>
    public static string InlineText(string fileText) =>
        fileText.Replace("\r\n", "\n").Replace('\r', '\n').Trim('\n');

    /// <summary>
    /// Границы выносимого блока: выделение без переводов строк по краям — они остаются на
    /// месте, иначе ссылка склеила бы соседние строки. null, если выносить нечего.
    /// </summary>
    public static (int Start, int End)? BlockRange(string text, int from, int to)
    {
        from = Math.Clamp(from, 0, text.Length);
        to = Math.Clamp(to, from, text.Length);
        while (from < to && text[from] is '\r' or '\n') from++;
        while (to > from && text[to - 1] is '\r' or '\n') to--;
        return string.IsNullOrWhiteSpace(text[from..to]) ? null : (from, to);
    }

    /// <summary>
    /// Текст ссылки на вынесенный блок — его первая непустая строка: короткая целиком,
    /// длинная — первыми словами с многоточием. Разметка заголовка и пункта списка в него
    /// не идёт, ссылки внутри строки — своим текстом. Пустая строка значит пустой якорь:
    /// такая ссылка показывает заголовок файла.
    /// </summary>
    public static string ExtractAnchor(string block)
    {
        var line = block.Split('\r', '\n').Select(l => l.Trim()).FirstOrDefault(l => l.Length > 0) ?? "";
        line = NeurodocCatalog.LinkRegex.Replace(line, "$1").TrimStart('#').TrimStart();
        foreach (var bullet in new[] { "- ", "* ", "+ ", "> " })
        {
            if (!line.StartsWith(bullet, StringComparison.Ordinal)) continue;
            line = line[bullet.Length..].TrimStart();
            break;
        }
        var words = WordSeparator.Split(line).Where(w => w.Length > 0).ToArray();
        var anchor = "";
        bool cut = false;
        for (int i = 0; i < words.Length; i++)
        {
            int longer = anchor.Length + 1 + words[i].Length;
            if (i == AnchorMaxWords || (i > 0 && longer > AnchorMaxChars))
            {
                cut = true;
                break;
            }
            anchor = i == 0 ? words[i] : anchor + " " + words[i];
        }
        // короткую строку берём целиком, сколько бы в ней ни было слов
        if (cut && line.Length <= AnchorMaxChars)
        {
            anchor = string.Join(' ', words);
            cut = false;
        }
        if (anchor.Length > AnchorMaxChars)
        {
            anchor = anchor[..AnchorMaxChars];
            cut = true;
        }
        anchor = anchor.TrimEnd(':', ',', ';', '.', ' ', '—', '-');
        return cut && anchor.Length > 0 ? anchor + "…" : anchor;
    }

    /// <summary>
    /// Встроить файл по ссылке под кареткой. <paramref name="text"/> — текст редактора файла
    /// <paramref name="sourceId"/>: ссылки в нём считаются по нему самому, он новее
    /// сохранённого.
    /// </summary>
    public static InlinePlan? PlanInline(NeurodocCatalog catalog, string sourceId, string text, int caret,
                                         out InlineProblem problem, out int linkCount)
    {
        problem = InlineProblem.NoLink;
        linkCount = 0;
        if (!NeurodocCatalog.IsNeurodocFile(sourceId))
        {
            problem = InlineProblem.NotHere;
            return null;
        }
        var links = FileLinks(sourceId, text);
        var link = links.FirstOrDefault(l => caret >= l.Start && caret <= l.End);
        if (link.Target == null) return null;
        var target = link.Target;
        if (!NeurodocCatalog.IsUuid(target))
        {
            problem = InlineProblem.NotContent;
            return null;
        }
        if (string.Equals(target, sourceId, StringComparison.OrdinalIgnoreCase))
        {
            problem = InlineProblem.SelfLink;
            return null;
        }
        if (!catalog.Exists(target))
        {
            problem = InlineProblem.Missing;
            return null;
        }
        linkCount = links.Count(l => string.Equals(l.Target, target, StringComparison.OrdinalIgnoreCase))
                    + catalog.CountLinksTo(target, sourceId);
        if (linkCount > 1)
        {
            problem = InlineProblem.Shared;
            return null;
        }
        var content = catalog.ReadFile(target);
        var inserted = RebaseLinks(InlineText(content), target, sourceId);
        return new InlinePlan(link.Start, link.End, inserted, target, content);
    }

    /// <summary>Вынести выделение в новый файл <paramref name="newId"/>.</summary>
    public static ExtractPlan? PlanExtract(string sourceId, string text, int from, int to, string newId,
                                           out ExtractProblem problem)
    {
        problem = ExtractProblem.Empty;
        if (!NeurodocCatalog.IsNeurodocFile(sourceId))
        {
            problem = ExtractProblem.NotHere;
            return null;
        }
        var range = BlockRange(text, Math.Min(from, to), Math.Max(from, to));
        if (range == null) return null;
        var (start, end) = range.Value;
        foreach (Match m in NeurodocCatalog.LinkRegex.Matches(text))
        {
            int linkEnd = m.Index + m.Length;
            if (start < linkEnd && end > m.Index && (m.Index < start || linkEnd > end))
            {
                problem = ExtractProblem.CutsLink;
                return null;
            }
        }
        var block = text[start..end].Replace("\r\n", "\n").Replace('\r', '\n');
        return new ExtractPlan(start, end,
            "[" + ExtractAnchor(block) + "](" + newId + ")",
            RebaseLinks(block, sourceId, newId) + "\n");
    }

    public static string Title(InlineProblem problem, int linkCount) => problem switch
    {
        InlineProblem.NotHere => "Здесь ссылок не бывает",
        InlineProblem.NoLink => "Курсор не на ссылке",
        InlineProblem.NotContent => "Этот файл не встраивается",
        InlineProblem.Missing => "Файла по ссылке нет",
        InlineProblem.SelfLink => "Ссылка на этот же файл",
        _ => $"На файл ведёт ссылок: {linkCount}",
    };

    public static string Subtitle(InlineProblem problem) => problem switch
    {
        InlineProblem.NotHere => $"Ссылки читаются только из root и файлов {NeurodocCatalog.ContentDir}",
        InlineProblem.NoLink => "Поставьте каретку на ссылку на файл",
        InlineProblem.NotContent => $"Встроить можно только файл из {NeurodocCatalog.ContentDir}",
        InlineProblem.Missing => "Ссылка битая — встраивать нечего",
        InlineProblem.SelfLink => "Файл нельзя встроить в самого себя",
        _ => "Встроить можно только файл с единственной ссылкой на него",
    };

    public static string Title(ExtractProblem problem) => problem switch
    {
        ExtractProblem.NotHere => "Здесь ссылок не бывает",
        ExtractProblem.Empty => "Ничего не выделено",
        _ => "Выделение режет ссылку",
    };

    public static string Subtitle(ExtractProblem problem) => problem switch
    {
        ExtractProblem.NotHere => $"Ссылки читаются только из root и файлов {NeurodocCatalog.ContentDir}",
        ExtractProblem.Empty => "Выделите блок текста, который уйдёт в новый файл",
        _ => "Выделите ссылку целиком или не задевайте её",
    };

    /// <summary>Ссылки текста на файлы каталога с разрешёнными целями (веб-адреса не в счёт).</summary>
    private static List<(int Start, int End, string? Target)> FileLinks(string sourceId, string text)
    {
        var result = new List<(int, int, string?)>();
        foreach (Match m in NeurodocCatalog.LinkRegex.Matches(text))
        {
            if (NeurodocCatalog.TryResolveLink(sourceId, m.Groups[2].Value, out var id))
                result.Add((m.Index, m.Index + m.Length, id));
        }
        return result;
    }
}
