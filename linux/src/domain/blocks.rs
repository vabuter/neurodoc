//! Перенос текста между файлами: «Встроить» (Ctrl+P) заменяет ссылку содержимым её
//! файла и удаляет файл, «Вынести» (Ctrl+Shift+P) уносит выделенный блок в новый файл
//! и оставляет на его месте ссылку. Чистые функции — редактор отдаёт текст, получает
//! готовые куски обратно. Повторяют `Services/Blocks.cs` (Windows) и `data/Blocks.kt`
//! (Android).

use regex::Captures;

use super::catalog::{
    dir_of, is_neurodoc_file, is_uuid, is_web_target, make_relative_target, try_resolve_link, NeurodocCatalog, CONTENT_DIR,
    LINK_REGEX,
};
use super::links::scan_links;

/// Длинную первую строку блока текст ссылки берёт не целиком, а первыми словами.
const ANCHOR_MAX_CHARS: usize = 60;
const ANCHOR_MAX_WORDS: usize = 6;

/// Переписывает пути в ссылках текста, который переезжает из файла `from_id` в файл
/// `to_id`: путь в ссылке считается от файла, где она написана, и из root в `_content`
/// (или обратно) он без пересчёта увёл бы не туда. UUID и веб-адреса от папки не
/// зависят и остаются как написаны; не разобравшийся путь — тоже: он и был битым.
pub fn rebase_links(text: &str, from_id: &str, to_id: &str) -> String {
    let to_dir = dir_of(to_id);
    if dir_of(from_id).eq_ignore_ascii_case(&to_dir) {
        return text.to_string();
    }
    LINK_REGEX
        .replace_all(text, |m: &Captures| {
            let raw = &m[2];
            if is_web_target(raw) || is_uuid(raw) {
                return m[0].to_string();
            }
            match try_resolve_link(from_id, raw) {
                Some(id) => format!("[{}]({})", &m[1], make_relative_target(&to_dir, &id)),
                None => m[0].to_string(),
            }
        })
        .into_owned()
}

/// Что встаёт на место ссылки: текст файла без пустых строк по краям. Перевод строки в
/// конце файла на месте ссылки внутри строки порвал бы её; переводы внутри — «\n»,
/// стиль файла редактор вернёт при записи.
pub fn inline_text(file_text: &str) -> String {
    file_text.replace("\r\n", "\n").replace('\r', "\n").trim_matches('\n').to_string()
}

/// Границы выносимого блока: выделение без переводов строк по краям — они остаются на
/// месте, иначе ссылка склеила бы соседние строки. None, если выносить нечего.
pub fn block_range(text: &str, from: usize, to: usize) -> Option<(usize, usize)> {
    // позиция посреди буквы сдвигается к её началу — резать UTF-8 нельзя
    let floor = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let mut from = floor(from);
    let mut to = floor(to).max(from);
    while from < to && matches!(text.as_bytes()[from], b'\n' | b'\r') {
        from += 1;
    }
    while to > from && matches!(text.as_bytes()[to - 1], b'\n' | b'\r') {
        to -= 1;
    }
    if text[from..to].trim().is_empty() { None } else { Some((from, to)) }
}

/// Текст ссылки на вынесенный блок — его первая непустая строка: короткая целиком,
/// длинная — первыми словами с многоточием. Разметка заголовка и пункта списка в него
/// не идёт, ссылки внутри строки — своим текстом. Пустая строка значит пустой якорь:
/// такая ссылка показывает заголовок файла.
pub fn extract_anchor(block: &str) -> String {
    let line = block.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = LINK_REGEX.replace_all(line, "$1");
    let mut line = line.trim_start_matches('#').trim_start();
    for bullet in ["- ", "* ", "+ ", "> "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            line = rest.trim_start();
            break;
        }
    }
    let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ']').filter(|w| !w.is_empty()).collect();
    let mut anchor = String::new();
    let mut cut = false;
    for (i, word) in words.iter().enumerate() {
        let longer = anchor.chars().count() + 1 + word.chars().count();
        if i == ANCHOR_MAX_WORDS || (i > 0 && longer > ANCHOR_MAX_CHARS) {
            cut = true;
            break;
        }
        if i > 0 {
            anchor.push(' ');
        }
        anchor.push_str(word);
    }
    // короткую строку берём целиком, сколько бы в ней ни было слов
    if cut && line.chars().count() <= ANCHOR_MAX_CHARS {
        anchor = words.join(" ");
        cut = false;
    }
    if anchor.chars().count() > ANCHOR_MAX_CHARS {
        anchor = anchor.chars().take(ANCHOR_MAX_CHARS).collect();
        cut = true;
    }
    let anchor = anchor.trim_end_matches([':', ',', ';', '.', ' ', '—', '-']);
    if cut && !anchor.is_empty() { format!("{anchor}…") } else { anchor.to_string() }
}

/// Почему встроить файл по ссылке нельзя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineProblem {
    /// Текущий файл не neurodoc: ссылок в нём не бывает.
    NotHere,
    NoLink,
    /// Ссылка ведёт на root или на файл в собственном формате.
    NotContent,
    Missing,
    SelfLink,
    /// На файл ведёт больше одной ссылки — встроив его в одно место, остальные бы порвали.
    Shared(usize),
}

impl InlineProblem {
    pub fn title(self) -> String {
        match self {
            Self::NotHere => "Здесь ссылок не бывает".into(),
            Self::NoLink => "Курсор не на ссылке".into(),
            Self::NotContent => "Этот файл не встраивается".into(),
            Self::Missing => "Файла по ссылке нет".into(),
            Self::SelfLink => "Ссылка на этот же файл".into(),
            Self::Shared(n) => format!("На файл ведёт ссылок: {n}"),
        }
    }

    pub fn subtitle(self) -> String {
        match self {
            Self::NotHere => format!("Ссылки читаются только из root и файлов {CONTENT_DIR}"),
            Self::NoLink => "Поставьте каретку на ссылку на файл".into(),
            Self::NotContent => format!("Встроить можно только файл из {CONTENT_DIR}"),
            Self::Missing => "Ссылка битая — встраивать нечего".into(),
            Self::SelfLink => "Файл нельзя встроить в самого себя".into(),
            Self::Shared(_) => "Встроить можно только файл с единственной ссылкой на него".into(),
        }
    }
}

/// Готовое встраивание: байтовый диапазон ссылки в тексте редактора, что встаёт на её
/// место, и файл, который после этого удаляется, — с текстом для отката.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub target: String,
    pub content: String,
}

/// Встроить файл по ссылке под кареткой (`caret` — байтовая позиция в `text`, тексте
/// редактора файла `source_id`). Ссылки в самом редакторе считаются по его тексту: он
/// новее сохранённого.
pub fn plan_inline(catalog: &NeurodocCatalog, source_id: &str, text: &str, caret: usize) -> Result<Inline, InlineProblem> {
    if !is_neurodoc_file(source_id) {
        return Err(InlineProblem::NotHere);
    }
    let links = scan_links(text, source_id);
    let link = links.iter().find(|l| !l.is_web && l.contains_caret(caret)).ok_or(InlineProblem::NoLink)?;
    let target = link.target.clone();
    if !is_uuid(&target) {
        return Err(InlineProblem::NotContent);
    }
    if target.eq_ignore_ascii_case(source_id) {
        return Err(InlineProblem::SelfLink);
    }
    if !catalog.exists(&target) {
        return Err(InlineProblem::Missing);
    }
    let here = links.iter().filter(|l| !l.is_web && l.target.eq_ignore_ascii_case(&target)).count();
    let total = here + catalog.count_links_to(&target, Some(source_id));
    if total > 1 {
        return Err(InlineProblem::Shared(total));
    }
    let content = catalog.read_file(&target).into_owned();
    let inserted = rebase_links(&inline_text(&content), &target, source_id);
    Ok(Inline { start: link.start, end: link.end, text: inserted, target, content })
}

/// Почему вынести выделение нельзя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractProblem {
    NotHere,
    Empty,
    /// Выделение режет ссылку: половина уехала бы в новый файл, половина осталась.
    CutsLink,
}

impl ExtractProblem {
    pub fn title(self) -> &'static str {
        match self {
            Self::NotHere => "Здесь ссылок не бывает",
            Self::Empty => "Ничего не выделено",
            Self::CutsLink => "Выделение режет ссылку",
        }
    }

    pub fn subtitle(self) -> String {
        match self {
            Self::NotHere => format!("Ссылки читаются только из root и файлов {CONTENT_DIR}"),
            Self::Empty => "Выделите блок текста, который уйдёт в новый файл".into(),
            Self::CutsLink => "Выделите ссылку целиком или не задевайте её".into(),
        }
    }
}

/// Готовый вынос: байтовый диапазон блока, ссылка на его место и текст нового файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extract {
    pub start: usize,
    pub end: usize,
    pub link: String,
    pub file_text: String,
}

/// Вынести выделение `from..to` (байты в `text`) в новый файл `new_id`.
pub fn plan_extract(source_id: &str, text: &str, from: usize, to: usize, new_id: &str) -> Result<Extract, ExtractProblem> {
    if !is_neurodoc_file(source_id) {
        return Err(ExtractProblem::NotHere);
    }
    let (start, end) = block_range(text, from.min(to), from.max(to)).ok_or(ExtractProblem::Empty)?;
    // режет — значит задевает запись [текст](цель), но не целиком; голый адрес не в счёт
    if LINK_REGEX.find_iter(text).any(|m| start < m.end() && end > m.start() && (m.start() < start || m.end() > end)) {
        return Err(ExtractProblem::CutsLink);
    }
    let block = text[start..end].replace("\r\n", "\n");
    Ok(Extract {
        start,
        end,
        link: format!("[{}]({new_id})", extract_anchor(&block)),
        file_text: format!("{}\n", rebase_links(&block, source_id, new_id)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "5c673c53-8ad9-49eb-9fb6-ffb3954848f0";

    #[test]
    fn rebase_rewrites_only_paths_between_folders() {
        let uuid_link = format!("[u]({ID})");
        let from_root = format!("см. [a](contract/auth/start.yaml), {uuid_link} и [w](https://a.b/c)");
        let moved = rebase_links(&from_root, "root", ID);
        assert_eq!(moved, format!("см. [a](../contract/auth/start.yaml), {uuid_link} и [w](https://a.b/c)"));
        assert_eq!(rebase_links(&moved, ID, "root"), from_root);
        // между файлами одной папки ничего не меняется
        assert_eq!(rebase_links(&moved, ID, "0b5c3f1e-0000-4000-8000-000000000000"), moved);
        // путь наружу каталога разобрать нельзя — остаётся как был
        assert_eq!(rebase_links("[x](../../x)", ID, "root"), "[x](../../x)");
    }

    #[test]
    fn block_and_inline_trim_line_breaks_only() {
        let text = "a\n\n  блок\nвторой\n\nb";
        let (from, to) = block_range(text, 2, text.len() - 1).unwrap();
        assert_eq!(&text[from..to], "  блок\nвторой");
        assert_eq!(block_range(text, 1, 3), None);
        assert_eq!(inline_text("\r\nзаголовок\r\nтекст\r\n\r\n"), "заголовок\nтекст");
    }

    #[test]
    fn anchor_from_first_words() {
        assert_eq!(extract_anchor("\n## Ключевые идеи:\n- план"), "Ключевые идеи");
        assert_eq!(extract_anchor("- [подход](x) к разработке\nещё"), "подход к разработке");
        assert_eq!(
            extract_anchor("Напоминание следует поясу дома, а не телефону: если хозяин улетел в отпуск, полив всё равно приходит утром"),
            "Напоминание следует поясу дома, а не…"
        );
        assert_eq!(extract_anchor("Короткая строка из восьми слов, но в рамках лимита"), "Короткая строка из восьми слов, но в рамках лимита");
        assert_eq!(extract_anchor("a]b"), "a b");
        assert_eq!(extract_anchor("   \n"), "");
    }
}
