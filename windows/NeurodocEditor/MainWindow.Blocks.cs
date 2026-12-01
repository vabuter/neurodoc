using System.Text.RegularExpressions;
using Microsoft.UI.Xaml;
using NeurodocEditor.Services;

namespace NeurodocEditor;

/// <summary>
/// «Встроить» и «Вынести»: перенос текста между файлом и ссылкой на него.
/// </summary>
/// <remarks>
/// Встроить (Ctrl+P) — ссылка под кареткой заменяется содержимым своего файла, а файл
/// удаляется. Вынести (Ctrl+Shift+P) — выделенный блок уходит в новый файл, на его месте
/// остаётся ссылка. Можно ли и что именно вставить, решает <see cref="Blocks"/>; здесь —
/// правка текста, запись и удаление файлов и их откат.
///
/// Отмена правки — дело редактора, а файлы лежат на диске. Поэтому каждая операция
/// записывает в журнал затронутый файл с его текстом, и после Ctrl+Z / Ctrl+Shift+Z
/// файлы из журнала следуют за ссылками: ссылка вернулась — файл восстанавливается,
/// исчезла — удаляется (если его не правили и других ссылок на него нет). Журнал живёт
/// столько же, сколько история отмены, — до загрузки другого текста в редактор.
/// </remarks>
public sealed partial class MainWindow
{
    /// <summary>Файлы, встроенные или вынесенные в нынешней истории отмены, с их текстом.</summary>
    private readonly List<(string Id, string Content)> _blockJournal = new();

    private void OnInlineClick(object sender, RoutedEventArgs e) => InlineLinkAtCaret();

    private void OnExtractClick(object sender, RoutedEventArgs e) => ExtractSelection(fromButton: true);

    /// <summary>Ctrl+P: заменить ссылку под кареткой содержимым её файла и удалить файл.</summary>
    private void InlineLinkAtCaret()
    {
        if (_catalog == null || _currentId == null) return;
        var selection = Editor.Document.Selection;
        int caret = Math.Min(selection.StartPosition, selection.EndPosition);
        var plan = Blocks.PlanInline(_catalog, _currentId, GetEditorTextRaw(), caret,
                                     out var problem, out var linkCount);
        if (plan == null)
        {
            ShowCopyTip(InlineButton, Blocks.Title(problem, linkCount), Blocks.Subtitle(problem));
            return;
        }

        var title = _catalog.GetTitle(plan.Target);
        var inserted = plan.Text.Replace('\n', '\r');
        ReplaceLines(plan.Start, plan.End, inserted);
        // встроенный текст выделен: видно, что пришло, и его же можно сразу вынести обратно
        Editor.Document.Selection.SetRange(plan.Start, plan.Start + inserted.Length);
        // Сначала на диск уходит текст со встроенным содержимым, потом удаляется файл:
        // при сбое между ними текст окажется в двух местах, но не пропадёт.
        SaveCurrentFile();
        try
        {
            _catalog.DeleteFile(plan.Target);
            _blockJournal.Add((plan.Target, plan.Content));
        }
        catch (Exception ex)
        {
            _ = ShowErrorAsync("Не удалось удалить встроенный файл", ex.Message);
        }
        _viewStates.Remove(plan.Target);
        RemoveFromHistory(plan.Target);
        UpdatePanels();
        UpdateBlockButtons();
        ShowCopyTip(InlineButton, "Файл встроен", title);
    }

    /// <summary>Ctrl+Shift+P: унести выделенный блок в новый файл, оставив на его месте ссылку.</summary>
    /// <param name="fromButton">
    /// Щелчок по кнопке уводит фокус из редактора, и тогда выделение берётся запомненное.
    /// С клавиатуры — только текущее: давнее выделение унесло бы не тот текст.
    /// </param>
    private void ExtractSelection(bool fromButton)
    {
        if (_catalog == null || _currentId == null) return;
        var selection = Editor.Document.Selection;
        int from = Math.Min(selection.StartPosition, selection.EndPosition);
        int to = Math.Max(selection.StartPosition, selection.EndPosition);
        if (to <= from && fromButton) (from, to) = _lastSelection;

        var newId = NeurodocCatalog.NewFileId();
        var plan = Blocks.PlanExtract(_currentId, GetEditorTextRaw(), from, to, newId, out var problem);
        if (plan == null)
        {
            ShowCopyTip(ExtractButton, Blocks.Title(problem), Blocks.Subtitle(problem));
            return;
        }

        // сначала новый файл, потом ссылка на него: на диске ссылка не бывает битой
        try
        {
            _catalog.WriteFile(newId, plan.FileText);
        }
        catch (Exception ex)
        {
            _ = ShowErrorAsync("Не удалось создать файл", ex.Message);
            return;
        }
        _blockJournal.Add((newId, plan.FileText));
        ReplaceLines(plan.Start, plan.End, plan.Link);
        int after = plan.Start + plan.Link.Length;
        Editor.Document.Selection.SetRange(after, after);
        SaveCurrentFile();
        UpdateBlockButtons();
        ShowCopyTip(ExtractButton, "Вынесено в новый файл", _catalog.GetTitle(newId));
    }

    /// <summary>
    /// Доступность кнопок: «Вынести» — есть выделение в neurodoc-файле, «Встроить» —
    /// каретка на ссылке, которую и правда можно встроить (в том числе ссылка на файл
    /// единственная). Почему нельзя, объясняет само сочетание клавиш.
    /// </summary>
    private void UpdateBlockButtons()
    {
        bool neurodoc = _catalog != null && _currentId != null && NeurodocCatalog.IsNeurodocFile(_currentId);
        var selection = Editor.Document.Selection;
        ExtractButton.IsEnabled = neurodoc && selection.StartPosition != selection.EndPosition;
        int caret = Math.Min(selection.StartPosition, selection.EndPosition);
        // разбор всего текста — только когда каретка и правда на ссылке на файл
        InlineButton.IsEnabled = neurodoc
            && _links.Any(l => !l.IsWeb && caret >= l.Start && caret <= l.End)
            && Blocks.PlanInline(_catalog!, _currentId!, GetEditorTextRaw(), caret, out _, out _) != null;
    }

    /// <summary>После отмены или повтора: файлы из журнала следуют за ссылками в тексте.</summary>
    private void ReconcileBlocks()
    {
        if (_catalog == null || _currentId == null || _blockJournal.Count == 0) return;
        var linked = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (Match m in NeurodocCatalog.LinkRegex.Matches(GetEditorTextRaw()))
        {
            if (NeurodocCatalog.TryResolveLink(_currentId, m.Groups[2].Value, out var id))
                linked.Add(id);
        }

        bool restored = false;
        var stale = new List<string>();
        foreach (var (id, content) in _blockJournal)
        {
            bool here = linked.Contains(id);
            bool exists = _catalog.Exists(id);
            if (here && !exists)
            {
                try
                {
                    _catalog.WriteFile(id, content);
                    restored = true;
                }
                catch (Exception ex)
                {
                    _ = ShowErrorAsync("Не удалось восстановить файл", ex.Message);
                }
            }
            else if (!here && exists && _catalog.ReadFile(id) == content && _catalog.CountLinksTo(id, _currentId) == 0)
            {
                // файл удаляем, только если он такой, каким его оставила операция:
                // правку, сделанную в нём после, откат не должен уничтожить
                stale.Add(id);
            }
        }
        if (!restored && stale.Count == 0) return;

        // восстановленный файл уже на диске; текст со ссылкой (или без неё) — следом,
        // и только потом удаление: ссылка на диске не остаётся битой
        SaveCurrentFile();
        foreach (var id in stale)
        {
            try
            {
                _catalog.DeleteFile(id);
            }
            catch (Exception ex)
            {
                _ = ShowErrorAsync("Не удалось удалить файл", ex.Message);
            }
            RemoveFromHistory(id);
        }
        UpdatePanels();
        UpdateBlockButtons();
    }
}
