//! Translate Windows jobs and labels at the native boundary.
use crate::{codex::Job, model::RefreshGroup};
use codexdock_core::scheduling::{self, Priority, Work};
pub use scheduling::Kind;
pub type Task = scheduling::Task<Job>;
pub type Tasks = scheduling::Queue<Job>;

pub trait KindLabel {
    fn title(self) -> &'static str;
}
impl KindLabel for Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Login => "授权",
            Self::Verify => "校验",
            Self::Local => "本机",
            Self::Redeem => "用卡",
            Self::Wake => "唤醒",
            Self::Test => "测试",
            Self::Refresh => "刷新",
        }
    }
}

impl Job {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Login => Kind::Login,
            Self::Local => Kind::Local,
            Self::Verify => Kind::Verify,
            Self::Refresh | Self::AutoRefresh(_) => Kind::Refresh,
            Self::Redeem(_) => Kind::Redeem,
            Self::Message { test: None, .. } => Kind::Wake,
            Self::Message { .. } => Kind::Test,
        }
    }
}

impl Work for Job {
    fn kind(&self) -> Kind {
        self.kind()
    }
    fn priority(&self) -> Priority {
        match self {
            Self::AutoRefresh(RefreshGroup::Running) => Priority::Live,
            Self::AutoRefresh(RefreshGroup::Pool) => Priority::Pool,
            _ => Priority::Manual,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn message(wake: bool) -> Job {
        Job::Message {
            label: String::new(),
            prompt: String::new(),
            test: (!wake).then(|| crate::model::TestSettings::new("test", "high").unwrap()),
        }
    }
    #[test]
    fn saturated_refresh_does_not_block_other_kinds_and_results_can_reorder() {
        let mut tasks = Tasks::default();
        for i in 0..8 {
            let job = if i % 2 == 0 {
                Job::Refresh
            } else {
                Job::AutoRefresh(RefreshGroup::Pool)
            };
            assert!(tasks.push(i.to_string(), job).is_some());
            assert!(tasks.push(i.to_string(), Job::Refresh).is_none());
            assert!(tasks
                .push(i.to_string(), Job::AutoRefresh(RefreshGroup::Running))
                .is_none());
        }
        let mut running = std::iter::from_fn(|| tasks.start()).collect::<Vec<_>>();
        assert_eq!(running.len(), 4);
        for (id, job) in [
            ("auth", Job::Login),
            ("wake", message(true)),
            ("test", message(false)),
            ("switch", Job::Verify),
            ("card", Job::Redeem(String::new())),
            ("", Job::Local),
        ] {
            tasks.push(id.into(), job);
            let task = tasks.start().unwrap();
            assert_eq!(task.id, id);
            running.push(task);
        }
        assert_eq!(tasks.counts().count(), 7);
        for task in running.iter().rev() {
            assert_eq!(tasks.finish(task.ticket).unwrap().id, task.id);
            assert!(tasks.finish(task.ticket).is_none());
        }
        assert_eq!(tasks.counts().collect::<Vec<_>>(), [(Kind::Refresh, 0, 4)]);
    }
    #[test]
    fn profile_exclusion_and_cancelled_attempt_cannot_steal_retry() {
        let mut tasks = Tasks::default();
        tasks.push("a".into(), Job::Refresh);
        let refresh = tasks.start().unwrap();
        tasks.push("a".into(), Job::Login);
        tasks.push("a".into(), message(false));
        tasks.push("b".into(), message(false));
        let b = tasks.start().unwrap();
        assert_eq!(b.id, "b");
        assert!(tasks.start().is_none());
        tasks.cancel_login("a");
        tasks.finish(refresh.ticket);
        let test = tasks.start().unwrap();
        assert_eq!(test.job.kind(), Kind::Test);
        tasks.finish(test.ticket);
        tasks.push("a".into(), Job::Login);
        let first = tasks.start().unwrap();
        tasks.cancel_login("a");
        tasks.push("a".into(), Job::Login);
        assert!(tasks.start().is_none());
        assert!(tasks.finish(first.ticket).is_none());
        let retry = tasks.start().unwrap();
        assert_ne!(retry.ticket, first.ticket);
        assert!(tasks.finish(first.ticket).is_none());
        assert!(tasks.busy("a"));
        tasks.finish(retry.ticket);
        tasks.finish(b.ticket);
        assert!(tasks.idle());
    }
    #[test]
    fn login_cancellation_only_releases_its_own_slot() {
        let mut tasks = Tasks::default();
        let tickets =
            ["a", "b", "c", "d", "e", "f"].map(|id| tasks.push(id.into(), Job::Login).unwrap());
        for ticket in &tickets[..4] {
            assert_eq!(tasks.start().unwrap().ticket, *ticket);
        }
        assert!(tasks.start().is_none());
        tasks.cancel_login("e");
        tasks.cancel_login("b");
        let retry = tasks.push("b".into(), Job::Login).unwrap();
        assert!(tasks.push("c".into(), Job::Login).is_none());
        assert!(tasks.finish(tickets[1]).is_none());
        assert_eq!(tasks.start().unwrap().ticket, tickets[5]);
        assert_eq!(tasks.finish(tickets[2]).unwrap().id, "c");
        assert_eq!(tasks.start().unwrap().ticket, retry);
        assert!(tasks.finish(tickets[1]).is_none());
        for ticket in [retry, tickets[5], tickets[0], tickets[3]] {
            assert!(tasks.finish(ticket).is_some());
        }
        assert!(tasks.idle());
    }
}
