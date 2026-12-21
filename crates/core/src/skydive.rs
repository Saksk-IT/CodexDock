//! Plus Skydive trial. The normal Codex report remains the only source for
//! recovery, wake and switch decisions. No account identifiers are persisted.
use serde::{Deserialize, Serialize};
use serde_json::Value;

const WEEK: i64 = 7 * 24 * 60 * 60;
// https://help.openai.com/en/articles/20001753-skydive-holiday-promo
// 2027-01-02 10:00 PT. The 60-minute estimate only applies to this offer.
pub const ENDS_AT: i64 = 1_798_912_800;
const MINUTES: f64 = 60.;

pub fn for_plus(plan: &str) -> bool {
    plan.eq_ignore_ascii_case("plus")
}

/// Both IDs must come from the current profile. Match the login before issuing
/// a request, and check the returned identities again before exposing a balance.
pub struct Query {
    user: String,
    account: String,
}

impl Query {
    pub fn new(plan: &str, user: Option<&str>, account: Option<&str>, now: i64) -> Option<Self> {
        if !for_plus(plan) || now >= ENDS_AT {
            return None;
        }
        Some(Self {
            user: user.filter(|s| !s.trim().is_empty())?.to_owned(),
            account: account.filter(|s| !s.trim().is_empty())?.to_owned(),
        })
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn matches(&self, claims: &Value) -> bool {
        let auth = &claims["https://api.openai.com/auth"];
        auth["chatgpt_account_id"] == self.account
            && auth["chatgpt_user_id"]
                .as_str()
                .or_else(|| auth["user_id"].as_str())
                == Some(&self.user)
    }

    pub fn parse(&self, raw: &Value, now: i64) -> Option<Trial> {
        parse(raw, &self.user, &self.account, now)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub remaining: f64,
    // A rounded 100% used can still leave a fraction of a minute.
    pub exhausted: bool,
    pub minutes: u8,
    pub reset_at: Option<i64>,
    // True with no fixed timestamp denotes the rolling pre-use window.
    pub will_reset: Option<bool>,
}

fn parse(raw: &Value, user: &str, account: &str, now: i64) -> Option<Trial> {
    if raw["user_id"] != user
        || raw["account_id"] != account
        || raw["plan_type"] != "plus"
        || now >= ENDS_AT
    {
        return None;
    }
    let rate = &raw["rate_limit"];
    let mut trials = [&rate["primary_window"], &rate["secondary_window"]]
        .into_iter()
        .filter(|w| w["is_trial"] == true);
    let window = trials.next()?;
    if trials.next().is_some() || window["limit_window_seconds"] != WEEK {
        return None;
    }
    let used = window["used_percent"]
        .as_f64()
        .filter(|v| (0.0..=100.0).contains(v))?;
    let exhausted = rate["limit_reached"] == true || (used == 100. && rate["allowed"] != true);
    if !exhausted && rate["allowed"] == false {
        return None;
    }
    let remaining = if exhausted { 0. } else { 100. - used };
    let after = window["reset_after_seconds"]
        .as_i64()
        .filter(|s| (0..=WEEK).contains(s));
    let at = window["reset_at"]
        .as_i64()
        .filter(|t| *t > 0)
        .or_else(|| now.checked_add(after?));
    // Before first use, each read can return a new "now + 7 days" timestamp.
    let pending = remaining == 100.
        && (after == Some(WEEK)
            || (after.is_none() && at.is_some_and(|t| (t - now - WEEK).abs() <= 60)));
    let (reset_at, will_reset) =
        if window["will_reset"] == false || at.is_some_and(|t| t >= ENDS_AT) {
            (None, Some(false))
        } else if pending {
            (None, Some(true))
        } else {
            (at, at.map(|_| true))
        };
    Some(Trial {
        remaining,
        exhausted,
        minutes: (remaining * MINUTES / 100.).round() as u8,
        reset_at,
        will_reset,
    })
}

/// Static hints substitute for numbers that would otherwise round to zero.
/// Dates, numeric formatting and drawing stay native to each platform.
pub struct Hints {
    pub percent: &'static str,
    pub estimate: &'static str,
    pub reset: &'static str,
}

pub fn hints(remaining: f64, exhausted: bool, will_reset: Option<bool>) -> Hints {
    Hints {
        percent: if !exhausted && remaining < 1. {
            "<1%"
        } else {
            ""
        },
        estimate: if exhausted {
            "0 分钟"
        } else if remaining * MINUTES < 100. {
            "不足 1 分钟"
        } else {
            ""
        },
        reset: match will_reset {
            Some(true) => "首次使用后 7 天重置",
            Some(false) => "本期不再重置",
            None => "重置时间未知",
        },
    }
}

pub fn status(
    available: bool,
    reset_at: Option<i64>,
    ends_at: i64,
    now: i64,
) -> Option<&'static str> {
    if now >= ends_at {
        Some("试用已结束")
    } else if !available {
        Some("暂不可用")
    } else if reset_at.is_some_and(|at| at <= now) {
        Some("待刷新")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
