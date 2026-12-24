//! Modal drafts are independent of the running queues. Resolve identities
//! again when applying a draft rather than trusting the old table position.
use super::*;
use crate::auth::{self, Credentials};
use uuid::Uuid;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Profile,
    Batch,
    Private,
    Auth,
    Callback,
    Identity,
    AccountNetwork,
    Import,
    CheckImport,
    Export,
    CheckExport,
    Notice,
    UnitEdit,
    UnitAccount,
    UnitNetwork,
    UnitFolder,
    UnitClient,
    UnitRate,
    LiveLog,
}

#[derive(Default)]
pub struct Notice {
    pub title: String,
    pub line: String,
    pub info: String,
    pub icon: &'static str,
    pub button: String,
    pub action: Action,
    pub unit: bool,
    pub warning: bool,
}
#[derive(Default)]
pub struct Inspector {
    pub page: Page,
    pub previous: Vec<Page>,
    pub notice: Notice,
    pub review: Option<super::live_controls::Review>,
    pub ticket: Option<u64>,
    pub full_record: Option<workbench::Record>,
    pub unit: super::unit_editor::Draft,
    pub ids: Vec<(String, Workspace)>,
    pub contact: Contact,
    pub network: Option<Uuid>,
    pub network_changed: bool,
    pub group_changed: bool,
    pub tags_changed: bool,
    pub external: bool,
    pub auto: bool,
    pub full: bool,
    pub password: bool,
    pub code: bool,
    pub export: [bool; 3],
    pub paste: bool,
    pub imports: Vec<transfer::Incoming>,
    pub skipped: usize,
    pub update_existing: bool,
    pub complete_export: bool,
    pub failed_files: Vec<String>,
    pub(super) import_mask: Vec<bool>,
    pub start: usize,
}
impl Inspector {
    pub(crate) fn load_sources(&mut self, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut rows = Vec::new();
        let mut failed = Vec::new();
        for path in paths {
            match transfer::read_file(path) {
                Ok(batch) => rows.extend(batch),
                Err(err) if paths.len() == 1 => return Err(err),
                Err(err) => {
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    failed.push(format!("{file}    {err}"));
                }
            }
            ensure!(rows.len() <= 10000, "每次最多检查 10000 个账号");
        }
        self.imports = rows;
        self.skipped = 0;
        self.failed_files = failed;
        self.import_mask.clear();
        Ok(())
    }

    /// Automatic filling needs every secret the login page asks for.
    pub fn can_automate(&self) -> bool {
        self.password && self.code
    }
    pub fn back(&mut self) -> bool {
        let Some(page) = self.previous.pop() else {
            return false;
        };
        self.page = page;
        self.start = 0;
        true
    }
    pub fn open(&mut self, page: Page) {
        self.previous.push(self.page);
        self.page = page;
        self.start = 0;
    }
    pub fn index(&self, m: &Model, n: usize) -> Option<usize> {
        let (id, workspace) = self.ids.get(n)?;
        m.accounts
            .iter()
            .position(|a| &a.id == id && &a.workspace == workspace)
    }
    pub fn current(&self, m: &Model) -> Result<usize> {
        self.index(m, 0).context("账号或工作区已经变化，请重新打开")
    }
    pub fn input(&mut self, k: usize, v: Vec<String>) -> Result<()> {
        let mut v = zeroize::Zeroizing::new(v);
        let value = v.first_mut().context("没有输入内容")?;
        match k {
            0 if self.ids.is_empty() => self.contact.email = value.trim().into(),
            1 => self.contact.alias = value.trim().into(),
            2 => {
                self.contact.group = value.trim().into();
                self.group_changed = true;
            }
            3 => {
                self.contact.tags = value.split([',', '，', '、']).map(str::to_owned).collect();
                self.tags_changed = true;
            }
            4 => {
                self.contact.until = value.trim().into();
                self.contact.note = v.get(1).cloned().unwrap_or_default();
            }
            5 => {
                self.imports = transfer::parse_text(value)?;
                self.import_mask.clear();
                self.failed_files.clear();
                self.skipped = 0;
            }
            _ => bail!("当前资料不能修改"),
        }
        Ok(())
    }
}
impl App {
    pub(crate) fn show_inspector(&mut self, panel: Inspector) {
        self.inspector = panel;
        self.popup = Some(Popup::Inspector);
        self.sheet = 0.;
        self.sheet_end = 0.;
    }
    pub(super) fn open_inspector(&mut self, key: &str, k: usize) -> Result<()> {
        let mut draft = Inspector::default();
        let ids = match key {
            "addSheet" => vec![],
            "importSheet" => {
                draft.page = Page::Import;
                vec![]
            }
            "exportSheet" | "editBatch" => {
                ensure!(
                    key != "editBatch" || !self.selected.is_empty(),
                    "请先选择要编辑的账号"
                );
                let ids = self.batch();
                ensure!(!ids.is_empty(), "当前没有可用账号");
                draft.page = if key == "editBatch" {
                    Page::Batch
                } else {
                    Page::Export
                };
                draft.export = [true, false, false];
                ids
            }
            "profileSheet" | "authSheet" | "authFull" => {
                let a = self.data.accounts.get(k).context("找不到账号")?;
                draft.contact = a.contact.clone();
                draft.network = a.proxy;
                if key != "profileSheet" {
                    if self
                        .authorizations
                        .get(&a.id)
                        .is_some_and(|p| p.label().is_some())
                    {
                        return self.start_login(k, false);
                    }
                    draft.page = Page::Auth;
                    draft.full = key == "authFull";
                    if let Ok(fields) = Credentials::load(a) {
                        draft.password = fields.password().is_some();
                        draft.code = fields.code(now()).is_some();
                        draft.auto = draft.can_automate();
                    }
                }
                vec![k]
            }
            _ => bail!("未知操作"),
        };
        for id in ids {
            let a = &self.data.accounts[id];
            draft.ids.push((a.id.clone(), a.workspace.clone()));
        }
        self.show_inspector(draft);
        Ok(())
    }

    fn save_contacts(&mut self, authorize: bool) -> Result<()> {
        let d = &self.inspector;
        let add = d.ids.is_empty();
        if d.network_changed {
            self.data.route(d.network)?;
        }
        if add {
            ensure!(d.page == Page::Profile, "请重新打开添加账号");
            let mut contact = d.contact.clone();
            contact.clean()?;
            let ids = self.data.import(vec![contact])?;
            ensure!(ids.len() == 1, "此邮箱已存在，请在账号库重新授权");
            self.data.accounts.last_mut().unwrap().proxy = d.network;
        } else {
            let mut changes = vec![];
            for i in 0..d.ids.len() {
                let k = d
                    .index(&self.data, i)
                    .context("选择的账号或工作区已经变化")?;
                let a = &self.data.accounts[k];
                let mut c = a.contact.clone();
                if d.page == Page::Profile {
                    ensure!(d.contact.email == c.email, "账号邮箱已变更");
                    c.alias = d.contact.alias.clone();
                    c.until = d.contact.until.clone();
                    c.note = d.contact.note.clone();
                }
                if d.group_changed {
                    c.group = d.contact.group.clone();
                }
                if d.tags_changed {
                    c.tags = d.contact.tags.clone();
                }
                if d.network_changed {
                    ensure!(
                        !self.tasks.busy(&a.id) && !self.reserved(&a.id),
                        "请等待所选账号的后台任务和实例操作结束"
                    );
                }
                c.clean()?;
                changes.push((k, c));
            }
            for (k, c) in changes {
                let a = &mut self.data.accounts[k];
                a.edit_contact(c);
                if d.network_changed {
                    a.proxy = d.network;
                }
            }
        }
        self.commit()?;
        self.dismiss();
        if add {
            self.go(1);
            if authorize {
                return self.start_login(self.data.accounts.len() - 1, true);
            }
        }
        self.toast("账号资料已保存");
        Ok(())
    }
    pub(super) fn inspect_action(&mut self, key: &str, k: usize) -> Result<()> {
        use Page::*;
        let d = &mut self.inspector;
        match (d.page, key) {
            (Profile, "accountTools") => {
                let j = d.current(&self.data)?;
                self.dismiss();
                self.popup = Some(Popup::AccountTools(j));
            }
            (Profile | Batch, "profileField") => {
                let labels = [
                    "登录邮箱",
                    "显示名称",
                    "账号分组",
                    "标签",
                    "订阅有效期（YYYY-MM-DD）",
                ];
                let values = [
                    d.contact.email.clone(),
                    d.contact.alias.clone(),
                    d.contact.group.clone(),
                    d.contact.tags.join("，"),
                    d.contact.until.clone(),
                ];
                let title = *labels.get(k).context("没有该字段")?;
                let mut fields = vec![(title, values[k].clone())];
                if k == 4 {
                    fields.push(("备注", d.contact.note.clone()));
                }
                let hint = match k {
                    2 | 3 if d.page == Batch => {
                        "只替换修改的字段。清空内容会移除所选账号对应资料。"
                    }
                    3 => "多个标签用逗号分隔。降智标签会排除自动候选。",
                    _ => "点击保存资料后生效。",
                };
                self.form = Some(Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("panelInput", k),
                    title,
                    hint,
                    "完成",
                    &fields,
                )?);
            }
            (Profile | Batch, "profileNetwork") => d.open(AccountNetwork),
            (AccountNetwork, "draftProxy") => {
                d.network = if k == 0 {
                    None
                } else {
                    Some(self.data.proxies.get(k - 1).context("节点已变化")?.id)
                };
                d.network_changed = true;
                d.back();
            }
            (Profile | Batch, "saveContacts") => return self.save_contacts(k == 1),
            (Profile | Auth, "privateFields") => {
                if !d.ids.is_empty() {
                    let fields = Credentials::load(&self.data.accounts[d.current(&self.data)?])?;
                    d.password = fields.password().is_some();
                    d.code = fields.code(now()).is_some();
                }
                d.open(Private)
            }
            (Private | Auth, "copyField") => {
                let a = &self.data.accounts[d.current(&self.data)?];
                let fields = Credentials::load(a)?;
                match k {
                    0 => auth::copy(self.hwnd, &a.contact.email)?,
                    1 => auth::copy(self.hwnd, fields.password().context("未导入密码")?)?,
                    2 => auth::copy(
                        self.hwnd,
                        &fields.code(now()).context(fields.missing_code())?,
                    )?,
                    _ => return Ok(()),
                }
                self.toast("已复制，请妥善保管");
            }
            (Auth, "authMode") => {
                d.external = k == 1;
                d.auto = k == 2 && d.can_automate();
            }
            (Auth, "manualHelp") => d.open(Callback),
            (Callback, "prepareCallback") => {
                d.external = true;
                d.auto = false;
                d.open(Identity);
            }
            (Auth, "reviewIdentity") => d.open(Identity),
            (Identity, "authorizeTarget") => {
                let i = d.current(&self.data)?;
                ensure!(
                    self.data.accounts[i].contact.email == d.contact.email,
                    "邮箱已变化，请重新授权"
                );
                let (internal, auto) = (!d.external, d.auto);
                if auto {
                    self.start_auto_login(i)?;
                } else {
                    self.start_login(i, internal)?;
                }
                self.dismiss();
            }
            (Import, "importMode") => {
                if d.paste != (k == 1) {
                    d.imports.clear();
                    d.failed_files.clear();
                    d.import_mask.clear();
                    d.update_existing = false;
                    d.skipped = 0;
                    d.paste = k == 1;
                }
            }
            (Import, "pickSource") => {
                if d.paste {
                    self.form = Some(Form::new(
                        self.hwnd,
                        &self.canvas,
                        ("panelInput", 5),
                        "粘贴账号资料",
                        "每行一个账号。敏感字段只用于本机导入。",
                        "检查文本",
                        &[("*邮箱 或 邮箱----密码----2FA 密钥", String::new())],
                    )?);
                } else {
                    d.load_sources(&file_dialog(self.hwnd, false)?)?;
                }
            }
            (Import, "fileErrors") => {
                self.form = Some(Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("view", 0),
                    "无法导入的文件",
                    "这些文件将被跳过，其余有效资料可继续导入。",
                    "关闭",
                    &[("*文件名与原因", d.failed_files.join("\r\n"))],
                )?);
            }
            (Import, "local") => {
                self.dismiss();
                self.enqueue(0, Job::Local);
            }
            (Import, "updateExisting") => d.update_existing = !d.update_existing,
            (Import, "reviewImport") => {
                if d.imports.is_empty() {
                    return self.inspect_action("pickSource", 0);
                }
                d.import_mask = transfer::new_rows(&d.imports, &self.data);
                d.skipped = if d.update_existing {
                    0
                } else {
                    d.import_mask.iter().filter(|ok| !**ok).count()
                };
                d.open(CheckImport);
            }
            (CheckImport, "applyImport") => {
                ensure!(!d.imports.is_empty(), "请重新选择账号资料");
                ensure!(
                    d.import_mask == transfer::new_rows(&d.imports, &self.data),
                    "账号库发生变化，请返回重新核对"
                );
                if !d.update_existing {
                    if d.skipped == d.imports.len() {
                        d.back();
                        return Ok(());
                    }
                    transfer::retain_new(&mut d.imports, &self.data);
                }
                let rows = std::mem::take(&mut d.imports);
                let total = rows.len() + d.skipped;
                let failed = std::mem::take(&mut d.failed_files);
                d.back();
                let (added, updated) = self.import_accounts(rows)?;
                self.commit()?;
                self.dismiss();
                self.go(1);
                let summary = format!(
                    "新增 {added} 个，更新 {updated} 个，重复 {} 条",
                    total - added - updated
                );
                if failed.is_empty() {
                    self.toast(summary);
                } else {
                    self.form(
                        ("view", 0),
                        "JSON 导入结果",
                        &format!("{summary}。以下 {} 个文件未导入。", failed.len()),
                        "关闭",
                        &[("*文件名与原因", failed.join("\r\n"))],
                    )?;
                }
            }
            (Export, "includeField") if k < 3 => {
                if d.complete_export {
                    d.complete_export = false;
                    d.export = [true; 3];
                }
                d.export[k] = !d.export[k];
            }
            (Export, "fullExport") => d.complete_export = !d.complete_export,
            (Export, "reviewExport") => d.open(CheckExport),
            (CheckExport, "writeExport") => {
                if let Some(path) = file_dialog(self.hwnd, true)?.pop() {
                    ensure!(
                        path.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
                        "请选择 JSON 文件"
                    );
                    let accounts = (0..d.ids.len())
                        .map(|n| {
                            d.index(&self.data, n)
                                .map(|i| &self.data.accounts[i])
                                .context("账号已变化，请重新选择")
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let bytes = if d.complete_export {
                        transfer::export(&accounts, &self.root, true)?
                    } else {
                        transfer::export_selection(&accounts, &self.root, d.export)?
                    };
                    transfer::write_atomic(&path, &bytes)?;
                    self.dismiss();
                    self.toast("已导出 JSON，请妥善保管");
                }
            }
            (Batch | AccountNetwork, "sheetPage") => d.start = k,
            (UnitEdit | UnitAccount | UnitNetwork | UnitFolder | UnitClient | UnitRate, _) => {
                return self.unit_control(key, k)
            }
            (LiveLog, "sheetPage") => d.start = k,
            (LiveLog, "projectFilter" | "pendingFilter") => {
                let panel = d.review.as_mut().context("批次已变化")?;
                if key == "projectFilter" {
                    let max = panel
                        .live
                        .lock()
                        .unwrap()
                        .rows
                        .iter()
                        .map(|r| r.project_no)
                        .max()
                        .unwrap_or_default();
                    panel.project = if panel.project >= max {
                        0
                    } else {
                        panel.project + 1
                    };
                } else {
                    panel.pending = !panel.pending;
                }
                d.start = 0;
            }
            (LiveLog, "liveCheck" | "liveExport" | "allHistory") => {
                let id = &d.review.as_ref().context("请重新打开")?.unit;
                let i = self
                    .data
                    .units
                    .iter()
                    .position(|u| &u.profile.id == id)
                    .context("实例已变化")?;
                self.dismiss();
                if key == "allHistory" {
                    return self.load_logs();
                }
                return self.open_batch_control(key, i, k);
            }
            (Notice, "noticeOK") if d.review.is_some() => return self.confirm_batch_control(),
            (Notice, "noticeOK") if d.ticket.is_some() => return self.confirm_pending(),
            (Notice, "noticeOK") if d.full_record.is_some() => {
                let row = d.full_record.take().unwrap();
                self.dismiss();
                return self.form(
                    ("view", 0),
                    &row.title,
                    &row.who,
                    "返回任务记录",
                    &[("*完整回复", row.message)],
                );
            }
            (Notice, "noticeOK") if d.notice.action.0 == "applyArchive" => {
                let i = d.unit.index(&self.data).context("实例已变化")?;
                self.submit(("removeUnit", i), vec![])?;
                self.dismiss();
            }
            (Notice, "noticeOK") if d.notice.action.0 == "applyRenew" => {
                // Closing the dialog clears its accounts, so take them first.
                let ids = std::mem::take(&mut d.ids);
                self.dismiss();
                return self.apply_renewals(ids);
            }
            (Notice, "noticeOK") => {
                let action = d.notice.action;
                self.dismiss();
                if action.0 != "back" {
                    return self.handle(action);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl App {
    pub(crate) fn prompt(
        &mut self,
        title: &str,
        line: &str,
        info: &str,
        icon: &'static str,
        button: &str,
        action: Action,
    ) {
        self.show_inspector(Inspector {
            page: Page::Notice,
            notice: Notice {
                title: title.into(),
                line: line.into(),
                info: info.into(),
                icon,
                button: button.into(),
                action,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    pub(crate) fn poll_version(&mut self) -> bool {
        let Some(notify) = self.updater.tick(&self.data.updates) else {
            return false;
        };
        if notify && self.form.is_none() && self.popup.is_none() {
            if self.page == workbench::SETTINGS
                && self.ui.settings_tab == 3
                && self.updater.manual_check()
            {
                self.prompt(
                    "检查更新",
                    &self.updater.status.clone(),
                    "安装前会验证平台、签名和文件摘要。",
                    "guard",
                    "完成",
                    ("back", 0),
                );
            } else {
                self.toast(self.updater.status.clone());
            }
        }
        true
    }
}
