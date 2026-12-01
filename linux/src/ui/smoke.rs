//! Самопроверка интерфейса без рук: `NEURODOC_SMOKE=/папка` проходит по файлам,
//! режимам просмотра и диалогам, сохраняя снимок окна после каждого шага.
//! Нужна разработчику (и агенту), в обычной работе не включается.

use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use super::util::snapshot_to_png;
use crate::domain::blocks;
use crate::domain::links::scan_links;
use super::window::Win;
use crate::viewer::ViewMode;

pub fn run(win: Rc<Win>, dir: String) {
    glib::spawn_future_local(async move {
        let pause = || glib::timeout_future(Duration::from_millis(700));
        glib::timeout_future(Duration::from_millis(2000)).await;
        shot(&win, &dir, "01-root").await;

        // первая ссылка root
        let first = win.editor.links_on_line(0).into_iter().chain((1..40).flat_map(|l| win.editor.links_on_line(l))).find(|l| !l.is_web);
        if let Some(link) = first {
            win.open_file(&link.target, true);
            pause().await;
            shot(&win, &dir, "02-linked-file").await;
        }
        win.open_file("contract/auth/start.yaml", true);
        pause().await;
        pause().await;
        shot(&win, &dir, "03-yaml").await;
        win.open_file("README.md", true);
        pause().await;
        pause().await;
        shot(&win, &dir, "04-md").await;
        win.set_view_mode(ViewMode::Text);
        pause().await;
        shot(&win, &dir, "05-md-as-text").await;
        // схема BPMN из _content: расширения нет, формат выбирают кнопкой
        if let Some(svg) = win.smoke_first_svg() {
            win.open_file(&svg, true);
            pause().await;
            win.set_view_mode(ViewMode::Svg);
            pause().await;
            pause().await;
            shot(&win, &dir, "05a-svg").await;
            win.set_view_mode(ViewMode::Text);
        }
        // «как есть»: ссылки видны целиком, ничего не скрыто
        win.open_file("root", true);
        pause().await;
        win.smoke_set_raw(true);
        pause().await;
        shot(&win, &dir, "05b-raw").await;
        win.smoke_set_raw(false);
        pause().await;
        win.open_file("root", true);
        pause().await;
        win.show_find_bar();
        win.set_find_text("fikus");
        win.find_step(1);
        pause().await;
        shot(&win, &dir, "06-find").await;
        // правка при открытой панели поиска раньше роняла приложение (двойное заимствование)
        win.editor.buffer.insert_at_cursor("x");
        pause().await;
        win.editor.buffer.undo();
        win.close_find_bar();
        win.run_project_search("авториз");
        pause().await;
        shot(&win, &dir, "07-search").await;
        // дальше результаты поиска только отнимали бы место у карточек ниже (история git)
        win.run_project_search("");
        win.smoke_show_broken_links_card();
        pause().await;
        shot(&win, &dir, "08-broken").await;
        win.show_settings_dialog();
        pause().await;
        shot(&win, &dir, "09-settings").await;
        win.close_dialogs();
        pause().await;
        win.show_hotkeys_dialog();
        pause().await;
        shot(&win, &dir, "10-hotkeys").await;
        win.close_dialogs();
        pause().await;
        win.show_open_by_id_dialog();
        pause().await;
        shot(&win, &dir, "11-open").await;
        win.close_dialogs();
        pause().await;
        win.show_projects_dialog();
        pause().await;
        shot(&win, &dir, "12-projects").await;
        win.close_dialogs();
        pause().await;
        win.show_tip("copy_link", "Ссылка скопирована", "[пример](5c673c53-8ad9-49eb-9fb6-ffb3954848f0)");
        glib::timeout_future(Duration::from_millis(300)).await;
        shot(&win, &dir, "13-tip").await;
        win.toggle_broken_links_card();
        pause().await;
        shot(&win, &dir, "14-broken-toggle").await;
        // git: история, файлы коммита, дельта (каталог заранее сделан репозиторием)
        win.smoke_git_history();
        pause().await;
        pause().await;
        shot(&win, &dir, "15-git-history").await;
        win.smoke_git_select_first_commit();
        pause().await;
        pause().await;
        shot(&win, &dir, "16-git-files").await;
        win.smoke_git_first_diff();
        pause().await;
        pause().await;
        shot(&win, &dir, "17-git-diff").await;
        // root уже открыт, и open_file ничего не сделает: из дельты выходим в текст сами
        win.open_file("root", true);
        win.set_view_mode(ViewMode::Text);
        win.smoke_set_theme(crate::domain::settings::ThemeMode::Light);
        pause().await;
        pause().await;
        shot(&win, &dir, "18-light").await;
        win.smoke_set_theme(crate::domain::settings::ThemeMode::System);
        pause().await;
        check_link_hits(&win).await;
        check_scroll_kept(&win).await;
        check_disk_watch(&win).await;
        check_line_ops(&win).await;
        check_blocks(&win).await;
        win.window.close();
    });
}

/// Снимок окна в `dir/name.png`. WebKit посреди загрузки и окно сразу после смены темы
/// иногда отдают пустой узел — тогда несколько повторов с паузой. Ждём именно `await`, а
/// не крутим главный цикл вручную (`MainContext::iteration`): изнутри задачи это запускает
/// соседние задачи вложенно (слежение за диском, например), и GLib аварийно
/// останавливает процесс (EnterError).
async fn shot(win: &Win, dir: &str, name: &str) {
    let path = format!("{dir}/{name}.png");
    let mut result = snapshot_to_png(win.window.upcast_ref(), &path);
    for _ in 0..5 {
        if result.is_ok() {
            break;
        }
        glib::timeout_future(Duration::from_millis(100)).await;
        result = snapshot_to_png(win.window.upcast_ref(), &path);
    }
    match result {
        Ok(()) => eprintln!("smoke: {path}"),
        Err(e) => eprintln!("smoke: снимок {name} не удался: {e}"),
    }
}

/// Клик и наведение ловит каждая ссылка строки, а не только первая. Раньше вторая и
/// следующие не ловились: прямоугольник глифа брался из `iter_location`, а тот после
/// скрытой цели первой ссылки отдавал конец строки нулевого размера.
async fn check_link_hits(win: &Rc<Win>) {
    win.open_file("root", true);
    win.set_view_mode(ViewMode::Text);
    glib::timeout_future(Duration::from_millis(700)).await;
    let lines = win.editor.buffer.line_count();
    let Some(line) = (0..lines).find(|&l| win.editor.links_on_line(l).iter().filter(|s| !s.is_web).count() >= 2) else {
        eprintln!("smoke: попадание не проверялось — в root нет строки с двумя ссылками");
        return;
    };
    let hits = win.editor.smoke_link_hits(line);
    let caught = hits.iter().filter(|&&h| h > 0).count();
    let ok = caught == hits.len();
    eprintln!(
        "smoke: попадание — наведение ловят {caught} из {} ссылок строки {} root ({})",
        hits.len(),
        line + 1,
        if ok { "верно" } else { "НЕВЕРНО" }
    );
}

/// Прокрутка не должна сбрасываться сама. Раньше слежение за диском перечитывало каталог
/// по кругу (inotify сообщал и о чтении файлов), и просмотр раз в полсекунды прыгал в
/// начало. Проверка — числом в журнале: снимок прокрутку не покажет. Короткий файл
/// проверить нельзя, о чём и пишется.
async fn check_scroll_kept(win: &Rc<Win>) {
    let settle = || glib::timeout_future(Duration::from_millis(2000));
    let verdict = |before: f64, after: f64| if (before - after).abs() < 2.0 { "сохранилась" } else { "СБРОШЕНА" };

    win.open_file("root", true);
    // root уже открыт с шага поиска, и open_file ничего не сделает, а на экране всё ещё
    // дельта git: без выхода в текст мерили бы спрятанный редактор
    win.set_view_mode(ViewMode::Text);
    settle().await;
    // курсор проверяется на любой длине файла, прокрутка — только на длинном
    let (over, off) = hover_cycle(win).await;
    let ok = over == "pointer" && off == "text";
    eprintln!("smoke: курсор над ссылкой «{over}», вне ссылки «{off}» ({})", if ok { "верно" } else { "НЕВЕРНО" });
    let adj = win.editor.scroll.vadjustment();
    let target = ((adj.upper() - adj.page_size()) / 2.0).floor();
    if target < 50.0 {
        eprintln!("smoke: прокрутка редактора не проверялась — root короче окна");
    } else {
        adj.set_value(target);
        settle().await;
        eprintln!("smoke: прокрутка редактора в покое {target} → {} ({})", adj.value(), verdict(target, adj.value()));
        // перечитывание с диска и перекраска прочитанных ссылок перетэговывают весь буфер
        win.reload_from_disk(false);
        win.editor.set_visited(win.visited_set());
        settle().await;
        eprintln!("smoke: прокрутка редактора после перечитывания {target} → {} ({})", adj.value(), verdict(target, adj.value()));
        hover_cycle(win).await;
        settle().await;
        eprintln!("smoke: прокрутка редактора после наведений {target} → {} ({})", adj.value(), verdict(target, adj.value()));
    }

    win.open_file("README.md", true);
    // режим, выбранный раньше в этом же прогоне (шаг «MD как текст»), побеждает расширение
    win.set_view_mode(ViewMode::Md);
    settle().await;
    let room = win.smoke_eval("String(document.scrollingElement.scrollHeight - window.innerHeight)").await;
    let room: f64 = room.and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let target = (room / 2.0).floor();
    if target < 50.0 {
        eprintln!("smoke: прокрутка просмотра не проверялась — README.md короче окна");
        return;
    }
    win.smoke_eval(&format!("window.scrollTo(0, {target}); 'ok'")).await;
    settle().await;
    let after: f64 = win.smoke_eval("String(window.scrollY)").await.and_then(|s| s.parse().ok()).unwrap_or(-1.0);
    eprintln!("smoke: прокрутка просмотра MD в покое {target} → {after} ({})", verdict(target, after));
}

/// Наведение «мыши» на ссылку в видимой части и обратно, десять раз — как при прокрутке
/// колесом над текстом. Возвращает курсор редактора над ссылкой и вне её.
async fn hover_cycle(win: &Rc<Win>) -> (String, String) {
    let cursor = || win.editor.view.cursor().and_then(|c| c.name()).map(|n| n.to_string()).unwrap_or_default();
    let (mut over, mut off) = (String::new(), String::new());
    for _ in 0..10 {
        win.editor.smoke_hover_visible_link(true);
        over = cursor();
        glib::timeout_future(Duration::from_millis(50)).await;
        win.editor.smoke_hover_visible_link(false);
        off = cursor();
        glib::timeout_future(Duration::from_millis(50)).await;
    }
    (over, off)
}


/// Слежение за диском отличает свою запись от чужой по содержимому. Раньше событие
/// считалось своим, если приложение писало что угодно меньше секунды назад, — и чужая
/// правка сразу после автосохранения терялась: перечитывание не назначалось вовсе.
/// Здесь чужая правка приходит через ~200 мс после автосохранения (оно срабатывает через
/// 700 мс после правки), в другой файл и в тот же. Файлы потом возвращаются как были.
async fn check_disk_watch(win: &Rc<Win>) {
    let wait = |ms: u64| glib::timeout_future(Duration::from_millis(ms));
    let Some(dir) = win.smoke_catalog_root() else { return };
    let (root_file, readme) = (dir.join("root"), dir.join("README.md"));
    let (Ok(root_before), Ok(readme_before)) = (std::fs::read_to_string(&root_file), std::fs::read_to_string(&readme)) else {
        eprintln!("smoke: слежение не проверялось — нет root или README.md");
        return;
    };
    let ok = |good: bool| if good { "верно" } else { "НЕВЕРНО" };
    let type_at_end = |text: &str| {
        let mut end = win.editor.buffer.end_iter();
        win.editor.buffer.insert(&mut end, text);
    };
    win.open_file("root", true);
    win.set_view_mode(ViewMode::Text);
    wait(1500).await;

    let before = win.smoke_reload_count();
    type_at_end("\nправка самопроверки");
    wait(2500).await; // автосохранение, событие и дебаунс — с запасом
    let own = win.smoke_reload_count() - before;
    eprintln!("smoke: слежение — своё автосохранение перечитываний: {own} ({})", ok(own == 0));

    let marker = "внешняя правка самопроверки";
    type_at_end(" ещё");
    wait(900).await;
    let _ = std::fs::write(&readme, format!("{readme_before}\n{marker}\n"));
    wait(1500).await;
    let picked = win.smoke_catalog_text("README.md").contains(marker);
    eprintln!("smoke: слежение — чужая правка другого файла сразу после автосохранения {} ({})", if picked { "подхвачена" } else { "ПОТЕРЯНА" }, ok(picked));

    type_at_end(" и ещё");
    wait(900).await;
    let on_disk = std::fs::read_to_string(&root_file).unwrap_or_default();
    let _ = std::fs::write(&root_file, format!("{on_disk}\n{marker}"));
    wait(1500).await;
    let picked = win.editor.raw_text().contains(marker);
    eprintln!("smoke: слежение — чужая правка того же файла сразу после автосохранения {} ({})", if picked { "подхвачена" } else { "ПОТЕРЯНА" }, ok(picked));

    let _ = std::fs::write(&root_file, &root_before);
    let _ = std::fs::write(&readme, &readme_before);
    wait(1500).await;
    let restored = win.editor.raw_text() == root_before.replace("\r\n", "\n");
    eprintln!("smoke: слежение — возврат файлов подхвачен ({})", ok(restored));

    // файл с точкой в пути каталог в памяти не держит (открыт как по ссылке, читается с
    // диска мимо неё) — его чужая правка всё равно должна дойти до редактора
    let dot = dir.join(".smoke-watch.yml");
    let _ = std::fs::write(&dot, "before: 1\n");
    win.open_file(".smoke-watch.yml", true);
    win.set_view_mode(ViewMode::Text);
    wait(1500).await;
    let _ = std::fs::write(&dot, format!("after: 2 # {marker}\n"));
    wait(1500).await;
    let picked = win.editor.raw_text().contains(marker);
    eprintln!("smoke: слежение — чужая правка открытого файла с точкой {} ({})", if picked { "подхвачена" } else { "ПОТЕРЯНА" }, ok(picked));
    win.open_file("root", true);
    let _ = std::fs::remove_file(&dot);
    wait(1000).await;
}

/// Дублирование (Ctrl+D) и перенос строк (Ctrl+Shift+↑/↓) на тексте root: результат
/// сверяется с тем же действием над списком строк, каретка — по строке и колонке. В конце
/// всё откатывается через undo, и каждый шаг отката обязан вернуть предыдущее состояние:
/// операция — ровно один шаг истории.
async fn check_line_ops(win: &Rc<Win>) {
    let wait = |ms: u64| glib::timeout_future(Duration::from_millis(ms));
    win.open_file("root", true);
    win.set_view_mode(ViewMode::Text);
    wait(700).await;
    let ed = &win.editor;
    let original = ed.raw_text();
    let lines: Vec<String> = original.split('\n').map(str::to_string).collect();
    if lines.len() < 2 {
        eprintln!("smoke: строки не проверялись — в root меньше двух строк");
        return;
    }
    let caret = || {
        let it = ed.buffer.iter_at_mark(&ed.buffer.get_insert());
        (it.line(), it.line_offset())
    };
    let put = |line: i32, column: i32| {
        if let Some(it) = ed.buffer.iter_at_line_offset(line, column) {
            ed.place_cursor(&it);
        }
    };
    let column = (lines[0].chars().count() as i32).min(3);
    let last = lines.len() as i32 - 1;
    let mut failed = Vec::new();
    let mut check = |name: &str, expected: &[String], at: (i32, i32)| {
        let good = ed.raw_text() == expected.join("\n") && caret() == at;
        if !good {
            failed.push(name.to_string());
        }
    };

    put(0, column);
    ed.move_line(false);
    check("первая вверх", &lines, (0, column));

    ed.move_line(true);
    wait(100).await;
    let mut swapped = lines.clone();
    swapped.swap(0, 1);
    check("вниз", &swapped, (1, column));

    ed.move_line(false);
    wait(100).await;
    check("обратно вверх", &lines, (0, column));

    ed.duplicate_line();
    wait(100).await;
    let mut doubled = lines.clone();
    doubled.insert(1, lines[0].clone());
    check("дубль", &doubled, (1, column));

    // после дубля строк на одну больше: прежняя последняя теперь под номером last + 1
    let last_column = (lines[last as usize].chars().count() as i32).min(1);
    put(last + 1, last_column);
    ed.move_line(true);
    wait(100).await;
    let mut lowered = doubled.clone();
    lowered.insert(last as usize + 1, String::new());
    check("последняя вниз", &lowered, (last + 2, last_column));

    // каждая операция — ровно один шаг истории: откат проходит те же состояния назад
    for (name, expected) in [("откат последней", &doubled), ("откат дубля", &lines), ("откат вверх", &swapped), ("откат вниз", &lines)] {
        ed.buffer.undo();
        wait(100).await;
        if ed.raw_text() != expected.join("\n") {
            failed.push(name.to_string());
        }
    }
    let restored = ed.raw_text() == original;
    let verdict = if failed.is_empty() && restored { "верно".to_string() } else { format!("НЕВЕРНО: {failed:?}") };
    eprintln!("smoke: строки — дубль и перенос вверх/вниз, в том числе последней, и их откат ({verdict})");
    wait(1500).await; // автосохранение вернувшегося текста
}

/// «Встроить» (Ctrl+P) и «Вынести» (Ctrl+Shift+P) на root копии: файл исчезает с диска и
/// возвращается вслед за ссылкой — и при самой операции, и при её отмене и повторе. В
/// конце всё откатывается, и root на диске обязан совпасть с исходным.
async fn check_blocks(win: &Rc<Win>) {
    let wait = |ms: u64| glib::timeout_future(Duration::from_millis(ms));
    let Some(dir) = win.smoke_catalog_root() else { return };
    win.open_file("root", true);
    win.set_view_mode(ViewMode::Text);
    wait(700).await;
    let ed = &win.editor;
    let original = ed.raw_text();
    let plan = {
        let st = win.state.borrow();
        let Some(c) = st.catalog.as_ref() else { return };
        scan_links(&original, "root")
            .into_iter()
            .filter(|l| !l.is_web)
            .find_map(|l| blocks::plan_inline(c, "root", &original, l.start + 1).ok())
    };
    let Some(plan) = plan else {
        eprintln!("smoke: блоки не проверялись — в root нет ссылки, которую можно встроить");
        return;
    };
    let file = dir.join("_content").join(&plan.target);
    let on_disk = |path: &std::path::Path| std::fs::read_to_string(path).ok();
    let inlined = format!("{}{}{}", &original[..plan.start], plan.text, &original[plan.end..]);
    let mut failed: Vec<&str> = Vec::new();
    let mut check = |name: &'static str, good: bool| {
        if !good {
            failed.push(name);
        }
    };

    if let Some(at) = ed.iter_at_byte(&original, plan.start + 1) {
        ed.place_cursor(&at);
    }
    win.inline_link_at_caret();
    wait(300).await;
    check("встроить", ed.raw_text() == inlined && !file.exists());
    ed.buffer.undo();
    wait(300).await;
    check("откат встраивания", ed.raw_text() == original && on_disk(&file).as_deref() == Some(plan.content.as_str()));
    ed.buffer.redo();
    wait(300).await;
    check("повтор встраивания", ed.raw_text() == inlined && !file.exists());
    ed.buffer.undo();
    wait(300).await;
    check("второй откат встраивания", ed.raw_text() == original && file.exists());

    // вынести первую строку root
    let first_end = original.find('\n').unwrap_or(original.len());
    if let (Some(a), Some(b)) = (ed.iter_at_byte(&original, 0), ed.iter_at_byte(&original, first_end)) {
        ed.select_range(&a, &b);
    }
    win.extract_selection();
    wait(300).await;
    let text = ed.raw_text();
    match scan_links(&text, "root").into_iter().find(|l| l.start == 0 && !l.is_web) {
        Some(link) => {
            let created = dir.join("_content").join(&link.target);
            let expected_file = format!("{}\n", &original[..first_end]);
            check(
                "вынести",
                on_disk(&created).as_deref() == Some(expected_file.as_str()) && text[link.end..] == original[first_end..],
            );
            ed.buffer.undo();
            wait(300).await;
            check("откат выноса", ed.raw_text() == original && !created.exists());
            ed.buffer.redo();
            wait(300).await;
            check("повтор выноса", created.exists());
            ed.buffer.undo();
            wait(300).await;
            check("второй откат выноса", ed.raw_text() == original && !created.exists());
        }
        None => check("вынести", false),
    }
    wait(1500).await; // автосохранение вернувшегося текста
    let root_back = on_disk(&dir.join("root")).map(|t| t.replace("\r\n", "\n"));
    check("root на диске", root_back.as_deref() == Some(original.as_str()));
    let verdict = if failed.is_empty() { "верно".to_string() } else { format!("НЕВЕРНО: {failed:?}") };
    eprintln!("smoke: блоки — встроить и вынести, их откат и повтор, файлы на диске ({verdict})");
}
