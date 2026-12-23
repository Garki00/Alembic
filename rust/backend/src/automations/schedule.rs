use super::*;
use chrono::{DateTime, Datelike, Days, Months, NaiveTime, TimeZone};
use chrono_tz::Tz;

#[derive(PartialEq)]
pub(super) struct Schedule {
    start: DateTime<Tz>,
    kind: String,
    interval: i64,
    clock: NaiveTime,
    day: u32,
    days: Vec<u32>,
}
pub(super) fn normalize(mut v: V) -> Result<V> {
    let obj = v.as_object_mut().ok_or(INVALID)?;
    for (k, d) in [
        ("thinking", json!("none")),
        ("workspace_id", json!("")),
        ("new_conversation", json!(false)),
        ("interval", json!(1)),
        ("time_of_day", V::Null),
        ("month_day", V::Null),
        ("weekdays", V::Null),
    ] {
        obj.entry(k).or_insert(d);
    }
    for x in obj.values_mut() {
        if let V::String(s) = x {
            *s = s.trim().to_owned();
        }
    }
    if !v["new_conversation"].is_boolean()
        || !v["workspace_id"].is_string()
        || !v["thinking"].is_string()
        || ["name", "prompt", "provider_id", "model_id"]
            .iter()
            .any(|k| string(&v[k]).is_empty())
        || string(&v["name"]).chars().count() > 160
        || string(&v["prompt"]).chars().count() > 100000
    {
        return Err(INVALID);
    }
    if !v["weekdays"].is_null() {
        let days = v["weekdays"].as_array_mut().ok_or(INVALID)?;
        if !(1..=7).contains(&days.len()) || days.iter().any(|d| !matches!(d.as_u64(), Some(1..=7)))
        {
            return Err(INVALID);
        }
        days.sort_by_key(V::as_u64);
        days.dedup();
    }
    Schedule::parse(&v)?;
    Ok(pick(
        &v,
        "name prompt new_conversation workspace_id provider_id model_id thinking schedule start_at timezone interval time_of_day month_day weekdays",
    ))
}
fn seconds(t: DateTime<Tz>) -> f64 {
    t.timestamp_micros() as f64 / 1e6
}
impl Schedule {
    pub(super) fn parse(c: &V) -> Result<Self> {
        let tz = string(&c["timezone"]).parse::<Tz>().map_err(|_| INVALID)?;
        let start = DateTime::parse_from_rfc3339(string(&c["start_at"]))
            .map_err(|_| INVALID)?
            .with_timezone(&tz);
        let kind = string(&c["schedule"]);
        if !matches!(
            kind,
            "once" | "hours" | "minutes" | "monthly" | "weekly" | "weekdays" | "daily"
        ) {
            return Err(INVALID);
        }
        let interval = c
            .get("interval")
            .map_or(Some(1), V::as_i64)
            .filter(|n| (1..=10080).contains(n))
            .ok_or(INVALID)?;
        let clock = if c["time_of_day"].is_null() {
            start.time()
        } else {
            let s = string(&c["time_of_day"]);
            if s.len() != 5 {
                return Err(INVALID);
            }
            NaiveTime::parse_from_str(s, "%H:%M").map_err(|_| INVALID)?
        };
        let day = if c["month_day"].is_null() {
            start.day()
        } else {
            c["month_day"]
                .as_u64()
                .filter(|n| (1..=31).contains(n))
                .ok_or(INVALID)? as u32
        };
        let days = match kind {
            "weekdays" => (1..=5).collect(),
            "weekly" if c["weekdays"].is_null() => vec![start.weekday().number_from_monday()],
            "weekly" => serde_json::from_value(c["weekdays"].clone()).map_err(|_| INVALID)?,
            _ => (1..=7).collect(),
        };
        Ok(Self {
            start,
            kind: kind.into(),
            interval,
            clock,
            day,
            days,
        })
    }
    pub(super) fn next(&self, after: f64) -> Option<f64> {
        let start = seconds(self.start);
        match self.kind.as_str() {
            "once" => return (start > after).then_some(start),
            "hours" | "minutes" => {
                let step = (self.interval * if self.kind == "hours" { 3600 } else { 60 }) as f64;
                return Some(start + (((after - start) / step).floor() + 1.).max(0.) * step);
            }
            _ => {}
        }
        let tz = self.start.timezone();
        let mut date = DateTime::from_timestamp_micros((after.max(start) * 1e6).round() as i64)?
            .with_timezone(&tz)
            .date_naive();
        for _ in 0..9 {
            if self.kind == "monthly" {
                let last = date
                    .with_day(1)?
                    .checked_add_months(Months::new(1))?
                    .pred_opt()?
                    .day();
                date = date.with_day(self.day.min(last))?;
            }
            if self.days.contains(&date.weekday().number_from_monday()) {
                let wall = date.and_time(self.clock);
                // 与 zoneinfo 的 fold=0 一致，跳时缺口沿用切换前的偏移。
                let candidate = tz.from_local_datetime(&wall).earliest().or_else(|| {
                    let prior = wall.checked_sub_days(Days::new(1))?;
                    tz.from_local_datetime(&prior)
                        .earliest()?
                        .checked_add_signed(chrono::Duration::days(1))
                })?;
                let at = seconds(candidate);
                if at >= start && at > after {
                    return Some(at);
                }
            }
            date = if self.kind == "monthly" {
                date.with_day(1)?.checked_add_months(Months::new(1))?
            } else {
                date.succ_opt()?
            };
        }
        None
    }
}
