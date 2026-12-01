using Microsoft.UI.Xaml.Media;

namespace NeurodocEditor.Services;

/// <summary>
/// Шрифты, поставляемые вместе с приложением (Assets\Fonts), и дополнительные
/// имена, которые всегда предлагаются в настройках.
/// </summary>
public static class BundledFonts
{
    /// <summary>
    /// Файлы встроенных шрифтов: семейство → вес → файл. По файлу на каждое начертание
    /// из настроек: синтетическое утолщение полужирный от жирного не отличит.
    /// </summary>
    private static readonly Dictionary<string, Dictionary<int, string>> Files = new(StringComparer.OrdinalIgnoreCase)
    {
        ["Inter"] = new() { [400] = "Inter-Regular.ttf", [600] = "Inter-SemiBold.ttf", [700] = "Inter-Bold.ttf" },
        ["JetBrains Mono"] = new()
        {
            [400] = "JetBrainsMono-Regular.ttf",
            [600] = "JetBrainsMono-SemiBold.ttf",
            [700] = "JetBrainsMono-Bold.ttf",
        },
    };

    public static IEnumerable<string> Names => Files.Keys;

    /// <summary>
    /// Имена, добавляемые в список выбора, даже если шрифт не установлен:
    /// проприетарный Anthropic Sans нельзя распространять с приложением,
    /// но если он установлен у пользователя — он заработает.
    /// </summary>
    public static readonly string[] ExtraNames = { "Anthropic Sans" };

    public static bool IsBundled(string name) => Files.ContainsKey(name);

    /// <summary>
    /// Имя, под которым GDI показывает отдельное начертание встроенного шрифта: у
    /// статичного полужирного файла своё «семейство» — «Inter SemiBold». В списке шрифтов
    /// настроек ему не место: начертание выбирается отдельно.
    /// </summary>
    public static bool IsFaceName(string name) =>
        Files.Keys.Any(f => string.Equals(name, f + " SemiBold", StringComparison.OrdinalIgnoreCase));

    /// <summary>Файл начертания встроенного шрифта (нет такого веса — обычный), или null.</summary>
    private static string? FileName(string name, int weight) =>
        Files.TryGetValue(name, out var faces)
            ? faces.TryGetValue(weight, out var file) ? file : faces[400]
            : null;

    /// <summary>Путь к файлу начертания встроенного шрифта рядом с приложением, или null.</summary>
    public static string? FilePath(string name, int weight) =>
        FileName(name, weight) is { } file
            ? Path.Combine(AppContext.BaseDirectory, "Assets", "Fonts", file)
            : null;

    /// <summary>
    /// FontFamily для XAML: для встроенных шрифтов — ms-appx-путь к файлу нужного
    /// начертания с именем семейства, а запасным — обычный файл (XAML утолщит его сам).
    /// </summary>
    public static FontFamily CreateFontFamily(string name, int weight)
    {
        if (FileName(name, weight) is { } file)
        {
            var canonical = Files.Keys.First(k => string.Equals(k, name, StringComparison.OrdinalIgnoreCase));
            var regular = Files[canonical][400];
            return file == regular
                ? new FontFamily($"ms-appx:///Assets/Fonts/{file}#{canonical}")
                : new FontFamily($"ms-appx:///Assets/Fonts/{file}#{canonical}, ms-appx:///Assets/Fonts/{regular}#{canonical}");
        }
        return new FontFamily(name);
    }

    /// <summary>Вес начертания в виде, понятном XAML.</summary>
    public static Windows.UI.Text.FontWeight XamlWeight(int weight) => weight switch
    {
        >= 700 => Microsoft.UI.Text.FontWeights.Bold,
        >= 600 => Microsoft.UI.Text.FontWeights.SemiBold,
        _ => Microsoft.UI.Text.FontWeights.Normal,
    };
}
