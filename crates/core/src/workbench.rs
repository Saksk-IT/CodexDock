//! Native workbench projections. Presentation state never changes a binding.
use chrono::NaiveDate;

pub const FILTERS: [&str; 4] = ["全部", "运行中", "已停止", "低额度"];

pub fn matches(filter: usize, running: bool, low: bool, haystack: &str, query: &str) -> bool {
    let state = match filter {
        0 => true,
        1 => running,
        2 => !running,
        3 => low,
        _ => false,
    };
    state
        && (query.trim().is_empty()
            || haystack
                .to_lowercase()
                .contains(&query.trim().to_lowercase()))
}

/// Oldest day at the left, today at the right. Use calendar days, including
/// when a local clock change makes a day shorter or longer than 24 hours.
pub fn week_slot(today: NaiveDate, date: &str) -> Option<usize> {
    let age = (today - NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?).num_days();
    (0..7).contains(&age).then(|| (6 - age) as usize)
}

pub const TASK_FILTERS: [&str; 4] = ["全部", "进行中", "失败", "有回复"];

/// A batch may already have replies or failures while other rows still run.
pub fn task_matches(filter: usize, active: bool, failed: bool, replied: bool) -> bool {
    [true, active, failed, replied]
        .get(filter)
        .copied()
        .unwrap_or(false)
}

/// Tenths of a percent, with a missing value for an empty period.
pub fn usage_share(tokens: u64, total: u64) -> i32 {
    if total == 0 || tokens > total {
        return -1;
    }
    ((tokens as u128 * 1000 + (total / 2) as u128) / total as u128) as i32
}

pub const SCOPES: [&str; 3] = ["全部实例与账号", "已绑定账号", "备用账号"];

pub fn usage_visible(filter: usize, bound: bool) -> bool {
    match filter {
        0 => true,
        1 => bound,
        2 => !bound,
        _ => false,
    }
}

pub type Week = [Option<u64>; 7];

pub struct UsageReport {
    pub trend: Week,
    pub total: Option<u64>,
    /// Source index and period amount. Unknowns come after reported zeroes.
    pub rows: Vec<(usize, Option<u64>)>,
}

pub fn usage_report(weeks: &[Week], full_week: bool) -> UsageReport {
    let amount = |week: &Week| {
        if full_week {
            week.iter().flatten().copied().reduce(u64::saturating_add)
        } else {
            week[6]
        }
    };
    let trend = std::array::from_fn(|day| {
        weeks
            .iter()
            .filter_map(|line| line[day])
            .reduce(u64::saturating_add)
    });
    let mut rows: Vec<_> = weeks
        .iter()
        .enumerate()
        .map(|(i, line)| (i, amount(line)))
        .collect();
    rows.sort_by_key(|(_, amount)| std::cmp::Reverse(*amount));
    UsageReport {
        trend,
        total: amount(&trend),
        rows,
    }
}

pub const TOUR: [(&str, &str); 6] = [
    (
        "先添加一个账号",
        "点「添加账号」，按提示完成授权。\n已有导出的账号文件？也可以选择「导入账号」。",
    ),
    (
        "给项目建一个实例",
        "点「新建实例」，选择账号和工作目录。\n每个实例都有独立的登录状态和会话。",
    ),
    (
        "一眼看清剩余额度",
        "卡片显示剩余额度和重置时间。\n点击卡片顶部查看详情，在底部可以切换账号。",
    ),
    (
        "在实例里管理会话",
        "从「我的实例」打开一个项目，就能在这里查看\n最近会话、设置恢复规则和网络代理。",
    ),
    (
        "任务进度都在这里",
        "预热、唤醒、额度刷新和会话恢复都会记录在这里。\n展开一个任务，就能查看每个账号的结果。",
    ),
    (
        "腾出更多工作空间",
        "点击侧栏按钮收起或展开侧栏。\n将指针停在图标上可以查看名称。",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_preserve_scope() {
        assert!(matches(1, true, false, "接口\nLin@EXAMPLE.com", " lin@ "));
        assert!(matches(2, false, true, "接口\nLin", "口"));
        assert!(matches(3, false, true, "接口", ""));
        assert!(!matches(3, true, false, "a", "a"));
        assert!(!matches(1, false, true, "a", ""));
        assert!(!matches(0, true, true, "lin", "nora"));
    }
    #[test]
    fn partial_batches_match_multiple_tabs_and_shares_are_rounded_once() {
        for index in 0..4 {
            assert!(task_matches(index, true, true, true));
        }
        assert!(!task_matches(3, true, true, false));
        assert!(!task_matches(4, true, true, true));
        assert_eq!(usage_share(18_600, 70_000), 266);
        assert_eq!(usage_share(u64::MAX, u64::MAX), 1000);
        assert_eq!(usage_share(0, 0), -1);
        assert_eq!(usage_share(20, 10), -1);
    }
    #[test]
    fn missing_usage_is_not_zero_and_scope_precedes_aggregation() {
        assert!(usage_visible(0, false) && usage_visible(1, true) && usage_visible(2, false));
        assert!(!usage_visible(2, true) && !usage_visible(1, false));
        let mut rows = [[None; 7]; 4];
        rows[0][5] = Some(15);
        rows[1][6] = Some(0);
        rows[2][6] = Some(6);
        rows[3][6] = Some(6);
        let today = usage_report(&rows, false);
        assert_eq!(today.total, Some(12));
        assert_eq!(
            today.rows,
            vec![(2, Some(6)), (3, Some(6)), (1, Some(0)), (0, None)]
        );
        let week = usage_report(&rows, true);
        assert_eq!(week.rows[0], (0, Some(15)));
        assert_eq!(week.total, Some(27));
        assert_eq!(week.trend[0], None);
        assert_eq!(usage_report(&[], true).total, None);
    }
    #[test]
    fn local_week_has_seven_distinct_days() {
        let today = NaiveDate::from_ymd_opt(2024, 3, 6).unwrap();
        assert_eq!(week_slot(today, "2024-02-28"), None);
        assert_eq!(week_slot(today, "2024-02-29"), Some(0));
        assert_eq!(week_slot(today, "2024-03-06"), Some(6));
        assert_eq!(week_slot(today, "2024-03-07"), None);
        assert_eq!(week_slot(today, "bad"), None);
    }
}
