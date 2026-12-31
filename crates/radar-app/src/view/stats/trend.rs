//! Calendar buckets for the longer statistics windows. The backend already
//! assigned each battle to its 06:00 game day and filtered the requested range.
use super::*;

const WEEKLY_MAX: u16 = 90;

struct Bucket<'a> {
    // First and last active days within the selected range, including partial weeks.
    from: &'a str,
    to: &'a str,
    wins: u32,
    battles: u32,
}

impl Bucket<'_> {
    fn win_rate(&self) -> f64 {
        100.0 * f64::from(self.wins) / f64::from(self.battles)
    }

    fn label(&self, weekly: bool, ranges: bool) -> String {
        if !weekly {
            return self.from[..7].to_owned();
        }
        if ranges && self.from != self.to {
            format!("{} – {}", &self.from[5..], &self.to[5..])
        } else {
            self.from[5..].to_owned()
        }
    }
}

/// Use settled game-day counts in chronological order, never an average of
/// daily percentages. Day zero was Thursday, three days after Monday.
fn buckets(summary: &recent::Summary, days: u16) -> Vec<Bucket<'_>> {
    let mut result: Vec<Bucket<'_>> = Vec::new();
    #[derive(PartialEq)]
    enum Period<'a> { Week(i64), Month(&'a str) }
    let mut previous = None;
    for (date, card) in &summary.days {
        let g = &card.total;
        if g.battles == 0 { continue; }
        let Some(day) = recent::parse_day(date) else { continue };
        let period = if days <= WEEKLY_MAX { Period::Week((day + 3).div_euclid(7)) } else { Period::Month(&date[..7]) };
        if let Some(last) = result.last_mut().filter(|_| previous.as_ref() == Some(&period)) {
            last.to = date;
            last.wins += g.wins;
            last.battles += g.battles;
        } else {
            result.push(Bucket { from: date, to: date, wins: g.wins, battles: g.battles });
            previous = Some(period);
        }
    }
    result
}

/// A single rate per calendar period. No daily hit target is assigned to an
/// aggregate. History remains the route to a specific game day.
pub(super) fn draw(pen: &mut Pen, summary: &recent::Summary, card: &recent::Card, days: u16, clan: bool, y: f32) -> f32 {
    let points = buckets(summary, days);
    if points.is_empty() {
        return y;
    }
    let weekly = days <= WEEKLY_MAX;
    let (title, note) = if weekly {
        ("每周胜率", crate::lang::fmt("近 {} 天 · 周一起算", &[&days.to_string()]))
    } else {
        ("每月胜率", recent::place(None, days))
    };
    let top = heading(pen, y, title, "period_trend", &[(note, false)], None, 0.);
    let card_at = pen.card(top);
    let (left, right) = (pen.pane.0 + 60., pen.pane.1 - 20.);
    let (high, low) = (top + 30., top + 106.);
    let pos = |rate: f64| low - (low - high) * (rate / 100.) as f32;
    let quiet = (14., 500, MUTE);
    let value = (15., 600, INK);
    let slot = (right - left) / points.len() as f32;
    let ranges = pen.wide("12-31 – 12-31", quiet) + 6. <= slot;
    let labels: Vec<_> = points.iter().map(|p| p.label(weekly, ranges)).collect();
    let counts: Vec<_> = points.iter().map(|p| crate::lang::fmt("{} 场", &[&p.battles.to_string()])).collect();
    let compact = points.iter().any(|p| pen.width(&recent::p2(Some(p.win_rate())), value) + 5. > slot);
    let rates: Vec<_> = points.iter().map(|p| pct(Some(p.win_rate()), if compact { 1 } else { 2 })).collect();
    let mut width = 0.0f32;
    for i in 0..points.len() {
        width = width.max(pen.wide(&labels[i], quiet)).max(pen.wide(&counts[i], quiet)).max(pen.wide(&rates[i], value));
    }
    let last = points.len() - 1;
    let margin = (width + 5.).max(slot) * 0.5;
    let step = if last == 0 { slot } else { (right - left - 2. * margin) / last as f32 };
    let x = |i: usize| left + margin + step * i as f32;
    for pct in [0, 50, 100] {
        let y = pos(f64::from(pct));
        pen.item(Kind::Line {
            points: vec![(left, y), (right, y)], width: 1.,
            color: if pct == 50 { DEAD } else { LINE }, dash: (pct == 50).then_some((4., 4.)),
        });
        pen.text(&format!("{pct}%"), left - 8., y + 5., Align::Right, quiet);
    }
    if points.len() > 1 {
        let path = points.iter().enumerate().map(|(i, p)| (x(i), pos(p.win_rate()))).collect();
        pen.item(Kind::Line { points: path, width: 2.5, color: SAY, dash: None });
    }

    // Share the same tick spacing across the date, sample size and percentage.
    // All points retain their tooltip even on a compact window.
    let stride = ((width + 5.) / step).ceil().max(1.) as usize;
    for (i, p) in points.iter().enumerate() {
        let (cx, cy) = (x(i), pos(p.win_rate()));
        let color = if p.win_rate() >= 50. { recent::WIN_GREEN } else { recent::LOSS_RED };
        pen.fill(cx - 6., cy - 6., 12., 12., 6., hex(color));
        pen.item(Kind::Border { rect: Rect::new(cx - 6.75, cy - 6.75, 13.5, 13.5), radius: 6.75, color: WHITE, width: 1.5 });
        let tip = crate::lang::fmt("{} 至 {} · {} 胜 / {} 场 · 胜率 {}", &[
            p.from, p.to, &p.wins.to_string(), &p.battles.to_string(), &recent::p2(Some(p.win_rate())),
        ]);
        pen.say(Rect::new(cx - step / 2., high - 8., step, low - high + 50.), "period_point", Words::Text(tip), false, 0.);
        if i == 0 || i == last || (i.is_multiple_of(stride) && last - i >= stride) {
            pen.put(&rates[i], cx, cy - 11., Align::Center, value);
            pen.put(&labels[i], cx, low + 20., Align::Center, quiet);
            pen.put(&counts[i], cx, low + 38., Align::Center, quiet);
        }
    }
    let mut bottom = low + 50.;
    if !clan && let Some(lean) = card.lean {
        bottom = lean_tiles(pen, &lean, pen.pane.0 + 16., pen.pane.1 - pen.pane.0 - 32., bottom) + 12.;
    }
    pen.grow(card_at, bottom - top);
    bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(rows: &[(&str, u32, u32)]) -> recent::Summary {
        let mut summary = recent::Summary::default();
        for &(date, wins, battles) in rows {
            let total = recent::Group { wins, battles, ..Default::default() };
            summary.days.insert(date.into(), recent::Card { total, ..Default::default() });
        }
        summary
    }

    #[test]
    fn monday_weeks_cross_years_and_count_battles_instead_of_averaging_days() {
        let s = summary(&[("2020-12-30", 1, 1), ("2021-01-03", 0, 9), ("2021-01-04", 2, 2)]);
        for days in [15, 90] {
            let b = buckets(&s, days);
            assert_eq!(b.len(), 2);
            assert_eq!((b[0].label(true, true), b[0].from, b[0].to), ("12-30 – 01-03".into(), "2020-12-30", "2021-01-03"));
            assert_eq!((b[0].wins, b[0].battles, b[0].win_rate()), (1, 10, 10.0));
            assert_eq!((b[1].label(true, true), b[1].win_rate()), ("01-04".into(), 100.0));
        }
    }

    #[test]
    fn calendar_months_include_leap_day_and_skip_inactive_months() {
        let s = summary(&[("2023-12-31", 0, 1), ("2024-01-04", 0, 0), ("2024-02-01", 4, 5), ("2024-02-29", 1, 3), ("2024-03-01", 3, 4)]);
        for days in [91, 365] {
            let b = buckets(&s, days);
            assert_eq!(b.iter().map(|p| p.label(false, false)).collect::<Vec<_>>(), ["2023-12", "2024-02", "2024-03"]);
            assert_eq!((b[1].from, b[1].to, b[1].win_rate()), ("2024-02-01", "2024-02-29", 62.5));
            assert_eq!(b.iter().map(|p| p.battles).sum::<u32>(), 13);
        }
    }

    #[test]
    fn the_selected_range_not_the_number_of_active_days_chooses_the_scale() {
        let s = summary(&[("2026-06-01", 1, 2), ("2026-06-21", 0, 1)]);
        assert_eq!(buckets(&s, 90).len(), 2);
        assert_eq!(buckets(&s, 91).len(), 1);
        assert!(buckets(&summary(&[("2026-06-05", 0, 0)]), 90).is_empty());
    }
}
