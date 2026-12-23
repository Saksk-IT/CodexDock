//! The composer holds account IDs, not row positions. Re-read visibility at
//! confirmation and at dispatch so quota, verification or binding changes abort.
use super::*;

pub struct TaskDraft {
    pub mode: usize,
    pub prompts: [String; 3],
    pub settings: TestSettings,
    pub selected: HashSet<String>,
    pub offset: usize,
    pub confirming: bool,
    // Preserve the original library selection, including skipped accounts, across
    // model edits and changes in verification state during confirmation.
    pub library: Vec<(String, bool)>,
}

impl TaskDraft {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            mode: 0,
            prompts: [
                DEFAULT_TEST_PROMPT.into(),
                PELICAN.into(),
                DEFAULT_WAKE_PROMPT.into(),
            ],
            settings: TestSettings::new(
                DEFAULT_TEST_MODEL,
                TestSettings::default_effort(DEFAULT_TEST_MODEL),
            )?,
            selected: HashSet::new(),
            offset: 0,
            confirming: false,
            library: Vec::new(),
        })
    }
    pub fn wake(&self) -> bool {
        self.mode == 2
    }
    pub fn page(&self) -> usize {
        if self.wake() {
            3
        } else {
            4
        }
    }
    pub fn prompt(&self) -> &str {
        &self.prompts[self.mode]
    }
    pub fn enabled(&self, account: &Account) -> bool {
        !self.wake() || account.can_wake()
    }
}

impl App {
    pub(crate) fn compose_rows(&self, d: &TaskDraft) -> Vec<usize> {
        let mut rows = self.visible_accounts_on(d.page());
        if !d.library.is_empty() {
            let active: HashSet<_> = d
                .library
                .iter()
                .filter_map(|(id, verified)| verified.then_some(id))
                .collect();
            rows.retain(|i| active.contains(&self.data.accounts[*i].id));
        }
        rows
    }

    pub(super) fn apply_message(&mut self, v: Vec<String>) -> Result<()> {
        ensure!(self.popup == Some(Popup::NewTask), "请重新核对所选账号");
        let draft = self.ui.composer.as_mut().context("请重新打开任务")?;
        let prompt = v.into_iter().next().context("请输入提示词")?;
        ensure!(
            !draft.confirming && !prompt.trim().is_empty(),
            "请输入提示词"
        );
        if !draft.wake() {
            draft.settings = self
                .form
                .as_ref()
                .context("请重新打开设置")?
                .test_settings()?;
        }
        draft.prompts[draft.mode] = prompt;
        Ok(())
    }
    pub(super) fn compose_action(&mut self, key: &str, k: usize) -> Result<()> {
        ensure!(
            matches!(self.page, workbench::TASKS | 1),
            "请返回任务记录或账号库"
        );
        let draft = self.ui.composer.as_ref().context("请重新打开任务")?;
        let page = draft.page();
        if !draft.library.is_empty() && matches!(key, "reviewTask" | "dispatchTask" | "fullTask") {
            ensure!(
                self.page == 1
                    && self.selected.len() == draft.library.len()
                    && self
                        .batch()
                        .into_iter()
                        .map(|i| {
                            let a = &self.data.accounts[i];
                            (&a.id, a.active())
                        })
                        .eq(draft.library.iter().map(|(id, active)| (id, *active))),
                "可测试账号已变化，请关闭窗口重新核对"
            );
        }
        let rows = self.compose_rows(draft);
        let d = self.ui.composer.as_mut().unwrap();
        if d.confirming && !matches!(key, "reviseTask" | "dispatchTask") {
            return Ok(());
        }
        match key {
            "composeMode" if k < 3 => {
                if d.wake() != (k == 2) {
                    d.selected.clear();
                    d.offset = 0;
                }
                d.mode = k;
            }
            "editTask" => {
                let mut f = Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("draftMessage", 0),
                    if d.wake() {
                        "唤醒提示词"
                    } else {
                        "测智设置"
                    },
                    "应用后返回任务草稿。请核对提示词与所选账号，确认发送后才会消耗额度。",
                    "应用到草稿",
                    &[("*提示词", d.prompt().into())],
                )?;
                if !d.wake() {
                    f.add_test_settings(self.hwnd, &self.canvas)?;
                    f.restore_test_settings(&d.settings)?;
                }
                self.form = Some(f);
            }
            "taskAccount" => {
                ensure!(rows.contains(&k), "账号状态已变化，请重新选择");
                let a = &self.data.accounts[k];
                if !d.selected.remove(&a.id) {
                    ensure!(d.enabled(a), "当前账号不满足唤醒条件");
                    d.selected.insert(a.id.clone());
                }
            }
            "taskAll" => {
                let available = rows
                    .iter()
                    .map(|&i| &self.data.accounts[i])
                    .filter(|a| d.enabled(a))
                    .map(|a| a.id.clone())
                    .collect::<HashSet<_>>();
                if d.selected == available {
                    d.selected.clear()
                } else {
                    d.selected = available;
                }
            }
            "taskPage" if k < rows.len() => d.offset = k,
            "fullTask" => {
                let selected = rows
                    .into_iter()
                    .filter(|&i| {
                        d.selected.contains(&self.data.accounts[i].id)
                            && d.enabled(&self.data.accounts[i])
                    })
                    .collect();
                self.custom_test = d.mode == 0;
                self.dismiss();
                self.go(page);
                self.selected = selected;
            }
            "reviseTask" => d.confirming = false,
            "reviewTask" | "dispatchTask" => {
                let targets = rows
                    .into_iter()
                    .filter(|&i| {
                        d.selected.contains(&self.data.accounts[i].id)
                            && d.enabled(&self.data.accounts[i])
                    })
                    .collect::<Vec<_>>();
                ensure!(
                    !targets.is_empty() && targets.len() == d.selected.len(),
                    "可用账号已变化，请返回核对所选账号"
                );
                ensure!(!d.prompt().trim().is_empty(), "请输入提示词");
                if key == "reviewTask" {
                    d.confirming = true;
                    return Ok(());
                }
                ensure!(d.confirming, "请先确认发送范围");
                let (test, custom, prompt) = (
                    (!d.wake()).then(|| d.settings.clone()),
                    d.mode == 0,
                    d.prompt().to_owned(),
                );
                self.queue_messages(targets, test, custom, prompt)?;
                self.dismiss();
                self.load_records();
            }
            _ => {}
        }
        Ok(())
    }

    // Both the full account pages and the compact composer use this last check.
    pub(super) fn queue_messages(
        &mut self,
        targets: Vec<usize>,
        test: Option<TestSettings>,
        custom: bool,
        prompt: String,
    ) -> Result<()> {
        let wake = test.is_none();
        let label = if wake {
            "提前唤醒"
        } else if custom {
            "自定义测试"
        } else {
            PELICAN_LABEL
        };
        let kind = if wake { Kind::Wake } else { Kind::Test };
        ensure!(
            !targets.iter().any(|&k| {
                let id = &self.data.accounts[k].id;
                self.reserved(id)
                    || self.tasks.contains(kind, id)
                    || self.tasks.contains(Kind::Login, id)
            }),
            "所选账号中有正在授权、操作实例或执行同类任务的账号，请核对后再发送"
        );
        self.send_messages(targets, test, label, prompt)
    }
}
