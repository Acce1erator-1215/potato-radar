//! History filters stay local to this window. Selectors take a snapshot when opened so a
//! background refresh cannot change which ship or map is under the pointer.
use super::*;
use crate::lang::t;
use crate::recent::{Answer, BattleMode, Brief};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field { Date, Ship, Map, Division, Result }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Toggle, Clear, Menu(Field), Pick(usize), Prev, Next, Search, Return }

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    #[default]
    All,
    Last(u16),
    Day(Day),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultKind { Win, Loss, Draw, Pending, Recovered }

impl ResultKind {
    fn of(b: &Brief) -> Self {
        if b.recovered { Self::Recovered }
        else if b.unsettled { Self::Pending }
        else if b.is_draw() { Self::Draw }
        else if b.win == 1 { Self::Win }
        else { Self::Loss }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Win => "胜利",
            Self::Loss => "战败",
            Self::Draw => "平局",
            Self::Pending => "未结算",
            Self::Recovered => "对局破损",
        }
    }
}

#[derive(Clone, PartialEq)]
enum Value {
    All,
    Period(Period),
    Ship(String),
    Map(String),
    Division(u8),
    Result(ResultKind),
}

struct OptionRow {
    value: Value,
    text: String,
    search: String,
}

#[derive(Default)]
pub struct Filters {
    pub expanded: bool,
    pub menu: Option<Field>,
    pub period: Period,
    pub ship: Option<String>,
    ship_label: Option<String>,
    pub map: Option<String>,
    pub division: Option<u8>,
    pub result: Option<ResultKind>,
    pub from_card: bool,
    choices: Vec<OptionRow>,
    pub query: String,
    page: usize,
}

const PER_PAGE: usize = 9;

fn div_label(size: u8) -> &'static str {
    match size { 1 => "单排", 2 => "双排", 3 => "三排", _ => "未知" }
}

fn ship_key(b: &Brief) -> std::borrow::Cow<'_, str> {
    if b.own_ship.as_ref().is_some_and(|s| s.lesta) && !b.ship.ends_with('L') {
        format!("{}L", b.ship).into()
    } else {
        b.ship.as_str().into()
    }
}

fn normalized(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != '_').flat_map(char::to_lowercase).collect()
}

impl Period {
    fn label(self) -> String {
        match self {
            Self::All => t("日期").into_owned(),
            Self::Last(1) => t("今天").into_owned(),
            Self::Last(n) => crate::lang::fmt("近 {} 天", &[&n.to_string()]),
            Self::Day(d) => d.as_str().to_owned(),
        }
    }
}

impl Filters {
    pub fn count(&self) -> usize {
        [self.period != Period::All, self.ship.is_some(), self.map.is_some(), self.division.is_some(), self.result.is_some()]
            .into_iter().filter(|set| *set).count()
    }

    pub fn for_ship(ship: Id, size: u8, day: Option<Day>, window_days: u16) -> Self {
        Self { expanded: true, period: day.map_or(Period::Last(window_days), Period::Day), ship: Some(ship.as_str().into()),
            division: Some(size), from_card: true, ..Self::default() }
    }

    /// Only run on a new snapshot or a filter change. Keep the full list for mode counts and menus.
    pub fn apply(&self, days: &mut [(String, Vec<Entry>)], answer: Option<&Answer>, mode: BattleMode) {
        // A log can be years old when /recent is unavailable. The game day still starts at 06:00.
        let today = if matches!(self.period, Period::Last(_)) {
            let date = answer.filter(|a| recent::parse_day(&a.now).is_some()).map(|a| recent::today(&a.now)).unwrap_or_else(|| {
                let secs = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
                recent::local_date(secs.saturating_sub(6 * 3600))
            });
            recent::parse_day(&date)
        } else { None };
        let card = answer.filter(|_| self.from_card).and_then(|a| a.summary_for(mode.key())).and_then(|s| match self.period {
            Period::Day(day) => s.days.get(day.as_str()),
            _ => s.window(),
        });
        let ids = card.map(|c| c.rows.iter()
            .filter(|b| !b.unsettled && !b.recovered && self.ship.as_deref() == Some(b.ship.as_str())
                && self.division == Some(division(b.div)))
            .map(|b| Id::of(&b.id)).collect::<HashSet<_>>());
        for (date, rows) in days {
            let in_period = match self.period {
                Period::All => true,
                Period::Day(day) => date == day.as_str(),
                Period::Last(n) => today.zip(recent::parse_day(date)).is_some_and(|(now, then)| (0..i64::from(n)).contains(&(now - then))),
            };
            for e in rows {
                let b = &e.brief;
                let in_scope = if let Some(ids) = &ids {
                    e.recent_key.is_some_and(|(key, row_mode)| row_mode == mode && ids.contains(&key))
                } else {
                    // A fixed day can age out of the selected window while its /recent rows remain.
                    let eligible = !self.from_card || (matches!(self.period, Period::Day(_)) && !b.unsettled
                        && !b.recovered && e.recent_key.is_some_and(|(_, m)| m == mode));
                    eligible && in_period && self.ship.as_deref().is_none_or(|s| s == ship_key(b))
                        && self.division.is_none_or(|n| n == division(b.div))
                };
                e.visible = in_scope && self.map.as_deref().is_none_or(|m| m.eq_ignore_ascii_case(&b.map))
                    && self.result.is_none_or(|r| r == ResultKind::of(b));
            }
        }
    }

    pub fn close(&mut self) {
        self.menu = None;
        self.choices.clear();
        self.query.clear();
        self.page = 0;
    }

    pub fn open(&mut self, field: Field, days: &[(String, Vec<Entry>)], answer: Option<&Answer>, mode: BattleMode, prefs: Prefs) {
        let toggle = self.menu == Some(field);
        self.close();
        if toggle { return; }
        self.menu = Some(field);
        let mut push = |value, text: String, alt: &str| {
            let search = normalized(&format!("{text} {alt}"));
            self.choices.push(OptionRow { value, text, search });
        };
        push(Value::All, t("全部").into_owned(), "");
        match field {
            Field::Division => {
                for d in [1, 2, 3, 0] {
                    push(Value::Division(d), t(div_label(d)).into_owned(), "");
                }
            }
            Field::Result => {
                use ResultKind::*;
                for r in [Win, Loss, Draw, Pending, Recovered] {
                    push(Value::Result(r), t(r.label()).into_owned(), "");
                }
            }
            _ => {
                if field == Field::Date {
                    let mut windows = vec![1, 7, 30, 90];
                    if let Some(a) = answer { windows.push(a.window_days()); }
                    if let Period::Last(n) = self.period { windows.push(n); }
                    windows.sort_unstable();
                    windows.dedup();
                    for n in windows {
                        let p = Period::Last(n);
                        push(Value::Period(p), p.label(), "");
                    }
                }
                let empty = HashMap::new();
                let ships = answer.map_or(&empty, |a| &a.ships);
                let mut seen = HashSet::new();
                for e in days.iter().flat_map(|(_, entries)| entries).filter(|e| e.mode(self.from_card) == Some(mode)) {
                    let b = &e.brief;
                    if field == Field::Date {
                        if !b.day.is_empty() && seen.insert(b.day.clone()) {
                            push(Value::Period(Period::Day(Day::of(&b.day))), b.day.clone(), "");
                        }
                    } else if field == Field::Ship {
                        let key = ship_key(b);
                        if !b.ship.is_empty() && seen.insert(key.to_string()) {
                            let label = recent::brief_ship_name(b, ships, prefs.zh);
                            let label = if key.ends_with('L') { format!("{label} · RU") } else { label };
                            let original = b.own_ship.as_ref().or_else(|| ships.get(key.as_ref())).map_or("", |s| s.name.as_str());
                            let alt = format!("{} {original} {}", recent::brief_ship_name(b, ships, !prefs.zh), b.ship);
                            push(Value::Ship(key.into_owned()), label, &alt);
                        }
                    } else if !b.map.is_empty() && seen.insert(b.map.to_ascii_lowercase()) {
                        push(Value::Map(b.map.clone()), map_name(&b.map, prefs.maps), &b.map);
                    }
                }
            }
        }
    }

    fn matching(&self) -> Vec<usize> {
        let q = normalized(&self.query);
        self.choices.iter().enumerate().filter_map(|(i, c)| (q.is_empty() || (i > 0 && c.search.contains(&q))).then_some(i)).collect()
    }

    pub fn search(&mut self, q: String) {
        self.query = q.trim().to_owned();
        self.page = 0;
    }

    pub fn change_page(&mut self, next: bool) {
        if next && (self.page + 1) * PER_PAGE < self.matching().len() {
            self.page += 1;
        } else if !next {
            self.page = self.page.saturating_sub(1);
        }
    }

    pub fn pick(&mut self, i: usize) -> bool {
        let Some(choice) = self.choices.get(i) else { return false };
        if self.menu.is_some_and(|field| self.selected(field) == choice.value) {
            self.close();
            return true;
        }
        match &choice.value {
            Value::All => match self.menu {
                Some(Field::Date) => self.period = Period::All,
                Some(Field::Ship) => (self.ship, self.ship_label) = (None, None),
                Some(Field::Map) => self.map = None,
                Some(Field::Division) => self.division = None,
                Some(Field::Result) => self.result = None,
                None => return false,
            },
            Value::Division(d) => self.division = Some(*d),
            Value::Result(r) => self.result = Some(*r),
            Value::Period(p) => self.period = *p,
            Value::Ship(s) => (self.ship, self.ship_label) = (Some(s.clone()), Some(choice.text.clone())),
            Value::Map(m) => self.map = Some(m.clone()),
        }
        // Refining an existing split by result or map keeps the exact set of counted battles.
        self.from_card &= matches!(self.menu, Some(Field::Map | Field::Result));
        self.close();
        true
    }

    fn selected(&self, field: Field) -> Value {
        match field {
            Field::Date if self.period != Period::All => Value::Period(self.period),
            Field::Ship => self.ship.clone().map_or(Value::All, Value::Ship),
            Field::Map => self.map.clone().map_or(Value::All, Value::Map),
            Field::Division => self.division.map_or(Value::All, Value::Division),
            Field::Result => self.result.map_or(Value::All, Value::Result),
            Field::Date => Value::All,
        }
    }
}

pub fn division(n: u8) -> u8 {
    if (1..=3).contains(&n) { n } else { 0 }
}

pub(super) fn toggle(pen: &mut Pen, v: &View, f: &Filters, top: f32) -> f32 {
    let n = f.count();
    let suffix = if n == 0 { String::new() } else { format!(" ({n})") };
    let text = format!("{}{suffix} {}", t("筛选"), if f.expanded { "▴" } else { "▾" });
    let hit = Hit::HistoryFilter(Action::Toggle);
    let ink = (15.0, 600, if v.hover == Some(hit) { LINK } else { INK });
    let width = pen.wide(&text, ink);
    let end = pen.pane.1 - 2.0;
    pen.put(&text, end, top + base(25.5, 17.0), Align::Right, ink);
    pen.hit(Rect::new(end - width, top, width, 25.5), hit);
    end - width - 10.0
}

fn chip(pen: &mut Pen, v: &View, text: &str, rect: Rect, action: Action, active: bool) {
    let hit = Hit::HistoryFilter(action);
    let hover = v.hover == Some(hit);
    let inline = matches!(action, Action::Menu(_) | Action::Return);
    let ink = if inline {
        let color = if hover { LINK } else if active || action == Action::Return { INK } else { MUTE };
        (15.0, if active { 600 } else { 500 }, color)
    } else {
        let color = if active { INK } else if hover { HOVER } else { WHITE };
        pen.fill(rect.x, rect.y, rect.w, rect.h, 6.0, color);
        if !active {
            pen.item(Kind::Border { rect, radius: 6.0, color: parts::RULE, width: 1.0 });
        }
        if active { (14.0, 600, WHITE) } else { (14.0, 500, INK) }
    };
    let pad = if inline { 4.0 } else { 14.0 };
    let label = ellipsis(pen.measure, text, rect.w - pad, Style::face(Font::Ui), ink.0, ink.1);
    let (x, align) = if inline { (rect.x + 2.0, Align::Left) } else { (rect.x + rect.w * 0.5, Align::Center) };
    pen.put(&label, x, rect.y + base(rect.h, ink.0), align, ink);
    pen.hit(rect, hit);
    if label != text {
        pen.say(rect, "row", Words::Text(text.to_owned()), false, NAV);
    }
}

pub(super) fn bar(
    pen: &mut Pen, v: &View, f: &Filters, a: &Answer, mode: BattleMode, top: f32, count: (usize, usize),
) -> f32 {
    if !f.expanded && f.count() == 0 { return top; }
    let left = pen.pane.0;
    let width = pen.pane.1 - left;
    let mut y = top;
    let mut x = left;
    let count_label = format!("{} / {}", count.0, count.1);
    let count_ink = (15., 500, MUTE);
    if f.from_card {
        let label = t("← 单船数据");
        let rect = Rect::new(x, y, pen.wide(&label, (15., 500, INK)) + 4., 28.);
        chip(pen, v, &label, rect, Action::Return, false);
        x += rect.w + 10.;
    }
    let labels = [
        (Field::Date, f.period.label()),
        (Field::Ship, f.ship.as_ref().map(|key| {
            if !a.ships.contains_key(key) && let Some(label) = &f.ship_label {
                return label.clone();
            }
            let name = recent::ship_name(key, &a.ships, pen.zh);
            if key.ends_with('L') { format!("{name} · RU") } else { name }
        }).unwrap_or_else(|| t("舰艇").into_owned())),
        (Field::Map, f.map.as_ref().map(|m| map_name(m, pen.maps)).unwrap_or_else(|| t("地图").into_owned())),
        (Field::Division, t(f.division.map_or("组队", div_label)).into_owned()),
        (Field::Result, t(f.result.map_or("胜负", ResultKind::label)).into_owned()),
    ];
    for (field, name) in labels {
        if field == Field::Division && mode == BattleMode::Clan { continue; }
        let active = f.selected(field) != Value::All;
        if !active && !f.expanded { continue; }
        let open = f.menu == Some(field);
        let label = format!("{} {}", name, if open { "▴" } else { "▾" });
        let w = (pen.wide(&label, (15., 600, INK)) + 4.).clamp(44., width.min(188.));
        if x + w > pen.pane.1 {
            y += 34.;
            x = left;
        }
        chip(pen, v, &label, Rect::new(x, y, w, 28.), Action::Menu(field), active || open);
        x += w + 12.;
    }
    let reset = t("清除");
    let reset_w = pen.wide(&reset, (14., 600, LINK)) + 12.;
    let required = pen.wide(&count_label, count_ink) + if f.count() > 0 { reset_w + 10. } else { 0. };
    if x + required > pen.pane.1 { y += 34.; }
    let mut end = pen.pane.1;
    if f.count() > 0 {
        pen.put(&reset, end - 2., y + base(28., 14.), Align::Right, (14., 600, LINK));
        pen.hit(Rect::new(end - reset_w, y, reset_w, 28.), Hit::HistoryFilter(Action::Clear));
        end -= reset_w + 10.;
    }
    pen.put(&count_label, end, y + base(28., 15.), Align::Right, count_ink);
    y += 36.;
    let Some(field) = f.menu else { return y };
    if matches!(field, Field::Date | Field::Ship | Field::Map) {
        let input = Rect::new(left, y, (width - 148.).min(280.), 28.);
        pen.fill(left, y, input.w, 28., 6., WHITE);
        pen.item(Kind::Border { rect: input, radius: 6., color: LINE, width: 1. });
        let (text, color) = if f.query.is_empty() { (t("输入关键词").into_owned(), MUTE) } else { (f.query.clone(), INK) };
        pen.cut(&text, left + 9., y + base(28., 14.), input.w - 18., Align::Left, (14., 400, color));
        // The native EDIT uses the hit rectangle for its window. Never open it on a clipped sliver.
        if pen.seen(input).is_some_and(|r| r.h >= input.h - 0.5) {
            pen.hit(input, Hit::HistoryFilter(Action::Search));
        }
    }
    let matches = f.matching();
    let pages = matches.len().div_ceil(PER_PAGE);
    if pages > 1 {
        let right = pen.pane.1;
        if f.page > 0 {
            chip(pen, v, "‹", Rect::new(right - 142., y, 32., 28.), Action::Prev, false);
        }
        if f.page + 1 < pages {
            chip(pen, v, "›", Rect::new(right - 32., y, 32., 28.), Action::Next, false);
        }
        pen.put(&format!("{} / {pages}", f.page + 1), right - 71., y + base(28., 14.), Align::Center, (14., 500, MUTE));
    }
    if matches!(field, Field::Date | Field::Ship | Field::Map) { y += 34.; }
    if matches.is_empty() {
        pen.text("没有符合的选项", left, y + base(28., 14.), Align::Left, (14., 400, MUTE));
        return y + 36.;
    }
    let active = f.selected(field);
    let options = matches.iter().skip(f.page * PER_PAGE).take(PER_PAGE);
    let cols = if matches!(field, Field::Division | Field::Result) && width >= 600. { matches.len() } else { 3 };
    let step = (width + 6.) / cols as f32;
    let mut rows = 0;
    for (i, &index) in options.enumerate() {
        let op = &f.choices[index];
        let row = i / cols;
        let r = Rect::new(left + step * (i % cols) as f32, y + 34. * row as f32, step - 6., 28.);
        chip(pen, v, &op.text, r, Action::Pick(index), op.value == active);
        rows = row + 1;
    }
    y + 34. * rows as f32 + 4.
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(brief: Brief) -> Entry {
        Entry { brief, recent_key: None, logged: true, waiting: false, imported: false, visible: true }
    }

    #[test]
    fn recent_windows_include_the_first_game_day_but_not_tomorrow() {
        let mut answer = Answer { now: "2026-03-01T05:59:59".into(), ..Default::default() };
        for (n, first, older) in [(7, "2026-02-22", "2026-02-21"), (30, "2026-01-30", "2026-01-29"),
            (90, "2025-12-01", "2025-11-30"), (365, "2025-03-01", "2025-02-28")] {
            let mut days = ["2026-03-01", "2026-02-28", first, older].map(|d| (d.to_string(), vec![entry(Brief::default())]));
            let shown = |days: &[(String, Vec<Entry>)]| days.iter().map(|(_, rows)| rows[0].visible).collect::<Vec<_>>();
            let f = Filters { period: Period::Last(n), ..Default::default() };
            f.apply(&mut days, Some(&answer), BattleMode::Pvp);
            assert_eq!(shown(&days), [false, true, true, false], "{n} days before reset");
            answer.now = "2026-03-01T06:00:00".into();
            f.apply(&mut days, Some(&answer), BattleMode::Pvp);
            assert_eq!(shown(&days), [true, true, false, false], "{n} days after reset");
            answer.now = "2026-03-01T05:59:59".into();
            let single = Filters { period: Period::Day(Day::of(first)), ..Default::default() };
            single.apply(&mut days, None, BattleMode::Pvp);
            assert_eq!(shown(&days), [false, false, true, false]);
            Filters::default().apply(&mut days, None, BattleMode::Pvp);
            assert_eq!(shown(&days), [true; 4]);
        }
    }

    #[test]
    fn ship_map_and_division_intersect_across_log_and_summary_rows() {
        let wg = Brief { ship: "3340711376".into(), map: "42_Neighbors".into(), ..Default::default() };
        let ru = Brief { ship: "3340711376L".into(), ..wg.clone() };
        let log = Brief { own_ship: Some(recent::ShipInfo { lesta: true, ..Default::default() }), ..wg.clone() };
        let duo = Brief { div: 2, ..ru.clone() };
        let other = Brief { map: "46_Estuary".into(), ..ru.clone() };
        let mut days = [("2026-12-11".into(), vec![entry(wg), entry(ru), entry(log), entry(duo), entry(other)])];
        let mut f = Filters { ship: Some("3340711376L".into()), division: Some(0), ..Default::default() };
        f.open(Field::Map, &days, None, BattleMode::Pvp, Prefs::default());
        f.search(" 42 NEIGHBORS ".into());
        let options = f.matching();
        assert_eq!(options.len(), 1);
        assert!(f.pick(options[0]));
        assert_eq!(f.count(), 3);
        f.apply(&mut days, None, BattleMode::Pvp);
        assert_eq!(days[0].1.iter().map(|r| r.visible).collect::<Vec<_>>(), [false, true, true, false, false]);
    }

    #[test]
    fn a_missing_win_flag_is_not_enough_to_call_a_loss() {
        use ResultKind::*;
        for (brief, expected) in [
            (Brief::default(), Loss),
            (Brief { win: 1, ..Default::default() }, Win),
            (Brief { draw: true, ..Default::default() }, Draw),
            (Brief { v: "draw".into(), ..Default::default() }, Draw),
            (Brief { unsettled: true, ..Default::default() }, Pending),
            (Brief { recovered: true, win: 1, ..Default::default() }, Recovered),
            (Brief { recovered: true, ..Default::default() }, Recovered),
        ] {
            assert_eq!(ResultKind::of(&brief), expected);
        }
    }

    #[test]
    fn a_ship_link_uses_card_membership_but_opens_the_log_id() {
        let day = "2026-12-11";
        let ship = Id::of("3340711376L");
        let row = |id: &str| Brief { id: id.into(), ship: ship.as_str().into(), day: day.into(), mode: "pvp".into(), div: 2, ..Default::default() };
        let a = row("20261211_161000");
        let b = row("20261211_150000");
        let solo = Brief { div: 1, ..row("20261211_140000") };
        let mut answer = Answer::default();
        for brief in [&a, &b, &solo] {
            answer.battles.insert(brief.id.clone(), brief.clone());
        }
        let card = recent::Card { rows: vec![solo, b.clone(), a.clone()], ..Default::default() };
        answer.summary.days.insert(day.into(), card.clone());
        answer.summary.periods.insert("7d".into(), Some(card));
        let got = Got { answer, down: false };
        let log_id = "20261211_161001";
        let mut stale = super::super::tests::fixture();
        stale.mode = "ranked".into();
        let past = Past { id: log_id.into(), replay_id: Some(a.id.clone()), battle: stale,
            account: None, result: Some(Outcome::Win), duration: None, recovery: None };
        let mut days = hist_rows(&Lists { history: Some(&[past]), recent: Some(&got), ..Default::default() });
        assert_eq!(days[0].1[0].mode(false), Some(BattleMode::Ranked));
        assert_eq!(days[0].1[0].mode(true), Some(BattleMode::Pvp));
        days[0].1.push(entry(row("20261211_130000"))); // a log without a statistics row
        for period in [None, Some(Day::of(day))] {
            Filters::for_ship(ship, 2, period, 7).apply(&mut days, Some(&got.answer), BattleMode::Pvp);
            let ids: Vec<_> = days.iter().flat_map(|(_, rows)| rows).filter(|r| r.visible).map(|r| (r.brief.id.as_str(), r.logged)).collect();
            assert_eq!(ids, [(log_id, true), (b.id.as_str(), false)]);
        }
    }

    #[test]
    fn ship_history_keeps_the_selected_stats_window_and_its_exact_rows() {
        let ship = Id::of("3340711376");
        let first = Brief { id: "20250301_100000".into(), day: "2025-03-01".into(), div: 2, ship: ship.as_str().into(), ..Default::default() };
        let last = Brief { id: "20260228_080000".into(), day: "2026-02-28".into(), ..first.clone() };
        let mut a = recent::parse(r#"{"stats_days":365,"now":"2026-02-28T18:00:00"}"#).unwrap();
        for b in [&first, &last] { a.battles.insert(b.id.clone(), b.clone()); }
        let week = recent::Card { rows: vec![last.clone()], ..Default::default() };
        let year = recent::Card { rows: vec![first, last.clone()], ..Default::default() };
        a.summary.days.insert(last.day.clone(), week.clone());
        a.summary.periods.insert("7d".into(), Some(week));
        a.summary.periods.insert("selected".into(), Some(year));
        let got = Got { answer: a, down: false };
        let mut days = hist_rows(&Lists { recent: Some(&got), ..Default::default() });
        let mut f = Filters::for_ship(ship, 2, None, got.answer.window_days());
        assert_eq!(f.period, Period::Last(365));
        f.open(Field::Date, &days, Some(&got.answer), BattleMode::Pvp, Prefs::default());
        let choice = |n| f.choices.iter().filter(|c| c.value == Value::Period(Period::Last(n))).count();
        assert_eq!((choice(7), choice(365)), (1, 1));
        let year = f.choices.iter().position(|c| c.value == f.selected(Field::Date)).unwrap();
        assert!(f.pick(year) && f.from_card);
        let visible = |f: &Filters, days: &mut [(String, Vec<Entry>)]| {
            f.apply(days, Some(&got.answer), BattleMode::Pvp);
            days.iter().flat_map(|(_, rows)| rows).filter(|e| e.visible).count()
        };
        assert_eq!(visible(&f, &mut days), 2);
        let fixed = Filters::for_ship(ship, 2, Some(Day::of(&last.day)), got.answer.window_days());
        assert_eq!(visible(&fixed, &mut days), 1);
        f.open(Field::Date, &days, Some(&got.answer), BattleMode::Pvp, Prefs::default());
        let week = f.choices.iter().position(|c| c.value == Value::Period(Period::Last(7))).unwrap();
        assert!(f.pick(week) && !f.from_card);
        assert_eq!(visible(&f, &mut days), 1);
    }

    #[test]
    fn an_offline_history_does_not_turn_the_latest_old_game_into_today() {
        let old = "2001-01-01";
        let mut days = [(old.into(), vec![entry(Brief { day: old.into(), ..Default::default() })])];
        let missing_clock = Answer::default();
        for answer in [None, Some(&missing_clock)] {
            for n in [1, 7, 30, 90] {
                let f = Filters { period: Period::Last(n), ..Default::default() };
                f.apply(&mut days, answer, BattleMode::Pvp);
                assert!(!days[0].1[0].visible, "last {n}");
            }
            let fixed = Filters { period: Period::Day(Day::of(old)), ..Default::default() };
            fixed.apply(&mut days, answer, BattleMode::Pvp);
            assert!(days[0].1[0].visible);
        }
    }

    #[test]
    fn reselecting_the_current_chip_preserves_the_exact_split() {
        let ship = Id::of("3340711376");
        let day = "2026-12-11";
        let row = Brief { id: "20261211_161000".into(), day: day.into(), ship: ship.as_str().into(), ..Default::default() };
        let mut answer = Answer::default();
        answer.battles.insert(row.id.clone(), row.clone());
        answer.summary.days.insert(day.into(), recent::Card { rows: vec![row.clone()], ..Default::default() });
        let got = Got { answer, down: false };
        let mut days = hist_rows(&Lists { recent: Some(&got), ..Default::default() });
        days[0].1.push(entry(Brief { id: "20261211_130000".into(), ..row }));
        for field in [Field::Division, Field::Date, Field::Ship] {
            let mut f = Filters::for_ship(ship, 0, Some(Day::of(day)), 7);
            f.open(field, &days, Some(&got.answer), BattleMode::Pvp, Prefs::default());
            let index = f.choices.iter().position(|o| o.value == f.selected(field)).unwrap();
            assert!(f.pick(index));
            f.apply(&mut days, Some(&got.answer), BattleMode::Pvp);
            assert!(f.from_card, "{field:?} lost the return link");
            assert!(days[0].1[0].visible);
            assert!(!days[0].1[1].visible, "{field:?} included a log-only battle");
        }
    }

    #[test]
    fn a_fixed_day_split_keeps_its_battles_after_the_day_ages_out_of_stats() {
        let ship = Id::of("3340711376");
        let day = "2026-12-11";
        let row = Brief { id: "20261211_161000".into(), day: day.into(), div: 2, ship: ship.as_str().into(), ..Default::default() };
        let solo = Brief { id: "20261211_160000".into(), div: 1, ..row.clone() };
        let mut answer = Answer { now: "2026-12-18T05:59:59".into(), ..Default::default() };
        for b in [&row, &solo] { answer.battles.insert(b.id.clone(), b.clone()); }
        answer.summary.days.insert(day.into(), recent::Card { rows: vec![row, solo], ..Default::default() });
        let mut got = Got { answer, down: false };
        let f = Filters::for_ship(ship, 2, Some(Day::of(day)), 7);
        for aged_out in [false, true] {
            if aged_out {
                got.answer.now = "2026-12-18T06:00:00".into();
                got.answer.summary.days.clear();
            }
            let mut days = hist_rows(&Lists { recent: Some(&got), ..Default::default() });
            f.apply(&mut days, Some(&got.answer), BattleMode::Pvp);
            assert!(days[0].1[0].visible, "aged_out = {aged_out}");
            assert!(!days[0].1[1].visible);
        }
    }
}
