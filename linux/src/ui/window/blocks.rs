//! «Встроить» и «Вынести»: перенос текста между файлом и ссылкой на него.
//!
//! Встроить (Ctrl+P) — ссылка под кареткой заменяется содержимым своего файла, а файл
//! удаляется. Вынести (Ctrl+Shift+P) — выделенный блок уходит в новый файл, на его
//! месте остаётся ссылка. Решает, можно ли и что именно вставить, домен
//! (`domain::blocks`); здесь — правка текста, запись и удаление файлов и их откат.
//!
//! Отмена правки — дело редактора, а файлы лежат на диске. Поэтому каждая операция
//! записывает в журнал затронутый файл с его текстом, и после Ctrl+Z / Ctrl+Shift+Z
//! файлы из журнала следуют за ссылками: ссылка вернулась — файл восстанавливается,
//! исчезла — удаляется (если его не правили и других ссылок на него нет). Журнал живёт
//! столько же, сколько история отмены, — до загрузки другого текста в редактор.

use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::Win;
use crate::domain::blocks;
use crate::domain::catalog::{self, is_neurodoc_file};
use crate::domain::links::scan_links;

impl Win {
    /// Ctrl+P: заменить ссылку под кареткой содержимым её файла и удалить файл.
    pub fn inline_link_at_caret(self: &Rc<Self>) {
        let Some(current) = self.state.borrow().current_id.clone() else { return };
        let text = self.editor.raw_text();
        let caret = self.editor.iter_at_offset(self.editor.caret());
        let plan = {
            let st = self.state.borrow();
            let Some(c) = st.catalog.as_ref() else { return };
            blocks::plan_inline(c, &current, &text, self.editor.byte_of(&text, &caret))
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(problem) => {
                self.show_tip("inline", &problem.title(), &problem.subtitle());
                return;
            }
        };
        let (Some(a), Some(b)) = (self.editor.iter_at_byte(&text, plan.start), self.editor.iter_at_byte(&text, plan.end)) else {
            return;
        };
        let title = self.target_tip(&plan.target);
        let start = a.offset();
        self.editor.replace_range(&a, &b, &plan.text);
        // встроенный текст выделен: видно, что пришло, и его же можно сразу вынести обратно
        let end = start + plan.text.chars().count() as i32;
        self.editor.select_range(&self.editor.iter_at_offset(start), &self.editor.iter_at_offset(end));
        // Сначала на диск уходит текст со встроенным содержимым, потом удаляется файл:
        // при сбое между ними текст окажется в двух местах, но не пропадёт.
        self.save_current_file();
        let result = {
            let mut st = self.state.borrow_mut();
            let Some(c) = st.catalog.as_mut() else { return };
            let r = c.delete_file(&plan.target);
            if r.is_ok() {
                st.view_states.remove(&plan.target.to_lowercase());
                st.block_journal.push((plan.target.clone(), plan.content.clone()));
            }
            r
        };
        if let Err(e) = result {
            self.show_error("Не удалось удалить встроенный файл", &e.to_string());
        }
        self.remove_from_history(&plan.target);
        self.update_panels();
        self.update_block_actions();
        self.show_tip("inline", "Файл встроен", &title);
    }

    /// Ctrl+Shift+P: унести выделенный блок в новый файл, оставив на его месте ссылку.
    pub fn extract_selection(self: &Rc<Self>) {
        let Some(current) = self.state.borrow().current_id.clone() else { return };
        // только текущее выделение: кнопка фокус не забирает, а давнее выделение унесло
        // бы не тот текст
        let (from, to) = self.editor.selection();
        let max = self.editor.buffer.char_count();
        let (s, e) = (self.editor.iter_at_offset(from.clamp(0, max)), self.editor.iter_at_offset(to.clamp(0, max)));
        let text = self.editor.raw_text();
        let new_id = catalog::new_file_id();
        let plan = match blocks::plan_extract(&current, &text, self.editor.byte_of(&text, &s), self.editor.byte_of(&text, &e), &new_id) {
            Ok(plan) => plan,
            Err(problem) => {
                self.show_tip("extract", problem.title(), &problem.subtitle());
                return;
            }
        };
        let (Some(a), Some(b)) = (self.editor.iter_at_byte(&text, plan.start), self.editor.iter_at_byte(&text, plan.end)) else {
            return;
        };
        // сначала новый файл, потом ссылка на него: на диске ссылка не бывает битой
        let result = {
            let mut st = self.state.borrow_mut();
            let Some(c) = st.catalog.as_mut() else { return };
            let r = c.write_file(&new_id, &plan.file_text);
            if r.is_ok() {
                st.block_journal.push((new_id.clone(), plan.file_text.clone()));
            }
            r
        };
        if let Err(e) = result {
            self.show_error("Не удалось создать файл", &e.to_string());
            return;
        }
        let start = a.offset();
        self.editor.replace_range(&a, &b, &plan.link);
        self.editor.place_cursor(&self.editor.iter_at_offset(start + plan.link.chars().count() as i32));
        self.save_current_file();
        self.update_block_actions();
        let title = self.target_tip(&new_id);
        self.show_tip("extract", "Вынесено в новый файл", &title);
    }

    /// Доступность кнопок: «Вынести» — есть выделение в neurodoc-файле, «Встроить» —
    /// каретка на ссылке, которую и правда можно встроить (в том числе ссылка на файл
    /// единственная). Почему нельзя, объясняет само сочетание клавиш.
    pub fn update_block_actions(&self) {
        let st = self.state.borrow();
        let (Some(c), Some(id)) = (st.catalog.as_ref(), st.current_id.as_deref()) else {
            self.actions.inline.set_enabled(false);
            self.actions.extract.set_enabled(false);
            return;
        };
        let neurodoc = is_neurodoc_file(id);
        let (from, to) = self.editor.selection();
        self.actions.extract.set_enabled(neurodoc && to != from);
        let caret = self.editor.iter_at_offset(self.editor.caret());
        // разбор всего текста — только когда каретка и правда на ссылке на файл
        let can_inline = neurodoc
            && self.editor.link_at(&caret).is_some_and(|l| !l.span.is_web)
            && {
                let text = self.editor.raw_text();
                blocks::plan_inline(c, id, &text, self.editor.byte_of(&text, &caret)).is_ok()
            };
        self.actions.inline.set_enabled(can_inline);
    }

    /// После отмены или повтора: файлы из журнала следуют за ссылками в тексте.
    pub fn reconcile_blocks(self: &Rc<Self>) {
        let (current, journal) = {
            let st = self.state.borrow();
            match &st.current_id {
                Some(id) if !st.block_journal.is_empty() => (id.clone(), st.block_journal.clone()),
                _ => return,
            }
        };
        let text = self.editor.raw_text();
        let linked: HashSet<String> =
            scan_links(&text, &current).into_iter().filter(|l| !l.is_web).map(|l| l.target.to_lowercase()).collect();
        let mut restored = false;
        let mut stale = Vec::new();
        {
            let mut st = self.state.borrow_mut();
            let Some(c) = st.catalog.as_mut() else { return };
            for (id, content) in &journal {
                let here = linked.contains(&id.to_lowercase());
                let exists = c.exists(id);
                if here && !exists {
                    restored |= c.write_file(id, content).is_ok();
                } else if !here && exists && c.read_file(id) == content.as_str() && c.count_links_to(id, Some(&current)) == 0 {
                    // файл удаляем, только если он такой, каким его оставила операция:
                    // правку, сделанную в нём после, откат не должен уничтожить
                    stale.push(id.clone());
                }
            }
        }
        if !restored && stale.is_empty() {
            return;
        }
        // восстановленный файл уже на диске; текст со ссылкой (или без неё) — следом,
        // и только потом удаление: ссылка на диске не остаётся битой
        self.save_current_file();
        let mut failed = None;
        {
            let mut st = self.state.borrow_mut();
            if let Some(c) = st.catalog.as_mut() {
                for id in &stale {
                    if let Err(e) = c.delete_file(id) {
                        failed = Some(e.to_string());
                    }
                }
            }
        }
        if let Some(e) = failed {
            self.show_error("Не удалось удалить файл", &e);
        }
        for id in &stale {
            self.remove_from_history(id);
        }
        self.update_panels();
        self.update_block_actions();
    }

    /// Отмена и повтор приходят от самого GtkTextBuffer; сверяем файлы, когда правка уже
    /// применена, — обработчик сигнала срабатывает раньше неё.
    pub(super) fn wire_block_history(self: &Rc<Self>) {
        for redo in [false, true] {
            let w = self.clone();
            let schedule = move |_: &gtk::TextBuffer| {
                let w = w.clone();
                glib::idle_add_local_once(move || w.reconcile_blocks());
            };
            if redo {
                self.editor.buffer.connect_redo(schedule);
            } else {
                self.editor.buffer.connect_undo(schedule);
            }
        }
    }
}
