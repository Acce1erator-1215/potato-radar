//! The history chooser and the link from a ship's division breakdown.
use super::*;

impl Radar {
    pub(super) fn close_filter_menu(&mut self) {
        if self.filters.menu.is_some() {
            self.filter_seq = self.filter_seq.wrapping_add(1);
            self.dismiss_note_input();
            self.filters.close();
        }
    }

    pub(super) fn reset_filters(&mut self) {
        self.close_filter_menu();
        if self.filters.count() != 0 {
            for row in self.hist_days.iter_mut().flat_map(|(_, rows)| rows) {
                row.visible = true;
            }
        }
        self.filters = Filters::default();
        self.split_return = None;
        self.view.stats.split = None;
    }

    fn apply_filters(&mut self) {
        self.filters.apply(&mut self.hist_days, self.recent.as_ref().map(|g| &g.answer), self.view.mode);
        self.view.stats.flash = None;
        self.view.list = Scroll::default();
        self.view.pane = Scroll::default();
        self.reset_bar_hint();
        self.bump_scene();
    }

    pub(super) fn filter_action(&mut self, action: FilterAction) {
        if self.view.tab != Tab::History { return; }
        if action == FilterAction::Search {
            self.search_history();
            return;
        }
        self.filter_seq = self.filter_seq.wrapping_add(1);
        self.dismiss_note_input();
        match action {
            FilterAction::Toggle => {
                self.filters.close();
                self.filters.expanded = !self.filters.expanded;
            }
            FilterAction::Clear => {
                self.reset_filters();
                self.filters.expanded = true;
                self.apply_filters();
            }
            FilterAction::Menu(field) => {
                let mode = self.shown_mode();
                let answer = self.recent.as_ref().map(|g| &g.answer);
                self.filters.open(field, &self.hist_days, answer, mode, self.view.prefs);
            }
            FilterAction::Pick(i) => {
                if self.filters.pick(i) {
                    if !self.filters.from_card { self.split_return = None; }
                    self.apply_filters();
                }
            }
            FilterAction::Prev | FilterAction::Next => self.filters.change_page(action == FilterAction::Next),
            FilterAction::Return => {
                let Some((mut stats, pane)) = self.split_return.take() else { return };
                self.reset_filters();
                self.switch_tab(Tab::Stats);
                // A 06:00 refresh can retire the selected day during the visit to history.
                if let Some(day) = stats.day && self.active_summary().is_none_or(|s| !s.days.contains_key(day.as_str())) {
                    (stats.day, stats.shown, stats.pick) = (None, None, None);
                }
                (self.view.stats, self.view.pane) = (stats, pane);
                // Fit against the statistics page before tick() can clamp the old scroll against history.
                self.sync_day_page();
                self.reveal_split();
            }
            FilterAction::Search => unreachable!(),
        }
        self.hits.borrow_mut().clear();
        self.pressed = None;
        self.reset_bar_hint();
        self.bump_scene();
    }

    /// Reuse the native one-line editor (IME, paste, Enter and Esc), without writing any notes.
    fn search_history(&mut self) {
        let Some((post, waker)) = self.post.clone() else { return };
        let hit = Hit::HistoryFilter(FilterAction::Search);
        let Some(rect) = self.hits.borrow().iter().find(|h| h.1 == hit).map(|h| h.0) else { return };
        if self.filters.menu.is_none() || self.noting.swap(true, Ordering::AcqRel) { return; }
        input::arm_multiline(&self.note_hwnd);
        let (owner, scale, slot) = (dialog::owner(), self.view.scale.max(0.5), self.note_hwnd.clone());
        let (seq, text, busy) = (self.filter_seq, self.filters.query.clone(), self.noting.clone());
        std::thread::spawn(move || {
            if let Some(text) = input::ask(owner, rect, scale, &text, 64, slot) {
                let _ = post.send(News::HistoryQuery(seq, text));
                waker.wake();
            } else {
                busy.store(false, Ordering::Release);
            }
        });
    }

    fn split_card(&self, mode: recent::BattleMode) -> Option<(&recent::Card, Option<Day>, u16)> {
        let answer = &self.recent.as_ref()?.answer;
        let s = answer.summary_for(mode.key())?;
        if let Some(d) = self.view.stats.shown && let Some(card) = s.days.get(d.as_str()) {
            return Some((card, Some(d), answer.window_days()));
        }
        Some((s.window()?, None, answer.window_days()))
    }

    pub(super) fn show_split_history(&mut self, ship: Id, size: u8) {
        if self.view.tab != Tab::Stats || self.view.stats.split != Some(ship) || self.pending.is_some() || self.view.pending_days.is_some() { return; }
        let mode = self.shown_mode();
        let Some((card, day, days)) = self.split_card(mode) else { return };
        if mode == recent::BattleMode::Clan || !card.rows.iter().any(|b| !b.unsettled && !b.recovered
            && b.ship == ship.as_str() && view::history_filter::division(b.div) == size) { return; }
        self.split_return = Some((self.view.stats, self.view.pane));
        self.view.mode = mode;
        self.filters = Filters::for_ship(ship, size, day, days);
        self.switch_tab(Tab::History);
        self.apply_filters();
    }

    /// Fit the updated table first, otherwise the old scrollbar clamps the expanded last row.
    pub(super) fn reveal_split(&mut self) {
        if self.view.stats.split.is_none() { return; }
        self.scene();
        let Some(bounds) = self.split_bounds.get() else { return };
        let [pane, _, _, ships, _, _] = self.bars.get();
        let mut top = bounds.y;
        if let Some(b) = ships {
            let offset = top - b.area.y;
            let scroll = &mut self.view.stats.ships;
            scroll.fit(b.area.h, b.content);
            if offset < scroll.offset() || offset + bounds.h > scroll.offset() + b.area.h {
                scroll.jump(offset);
            }
            top -= scroll.offset();
        }
        if let Some(b) = pane {
            let scroll = &mut self.view.pane;
            scroll.fit(b.area.h, b.content);
            let correction = (top + bounds.h - b.area.bottom() + 8.).max(0.).min(top - b.area.y);
            if correction != 0. { scroll.jump(scroll.offset() + correction); }
        }
        self.bump_scene();
    }
}
