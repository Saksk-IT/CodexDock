//! Decide how far a login page can be filled from locally stored credentials.
//! Hosts read the page, type and click. This module never sees a secret and
//! hands the page back to the user whenever a step is not a plain form.
use serde::Deserialize;
use std::time::Duration;

/// The only origin that may receive a password or a one-time code.
pub const ORIGIN: &str = "https://auth.openai.com";
/// Codes that would expire while the form is in flight are not typed.
pub const MIN_CODE_LIFE: Duration = Duration::from_secs(5);

const SETTLE: Duration = Duration::from_millis(300);
const UNFAMILIAR: Duration = Duration::from_secs(8);
const SUBMIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Email,
    Password,
    Code,
    Consent,
}

impl Field {
    const fn name(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Password => "password",
            Self::Code => "code",
            Self::Consent => "consent",
        }
    }
}

/// Visible controls of one page. Never carries page text or input values.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Page {
    pub ready: bool,
    pub path: String,
    pub email: bool,
    pub password: bool,
    pub code: bool,
    pub choice: bool,
    pub consent: bool,
    pub challenge: bool,
    pub error: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Loading,
    Form(Field),
    Manual(Pause),
    Unfamiliar,
}

/// The user finishes this step. Filling resumes on the next known page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    Challenge,
    Verification,
    Workspace,
    External,
    Unfamiliar,
    Repeated,
    Stalled,
}

impl Pause {
    pub const fn text(self) -> &'static str {
        match self {
            Self::Challenge => "请在登录页完成人机验证，之后会继续自动填写。",
            Self::Verification => "请在登录页输入收到的验证码，之后会继续自动填写。",
            Self::Workspace => "请在登录页选择工作区并确认。",
            Self::External => "这是第三方登录页，请手动登录。",
            Self::Unfamiliar => "无法识别当前页面，请在登录页手动继续。",
            Self::Repeated => "登录页再次要求填写。为避免锁号，请手动继续。",
            Self::Stalled => "登录页没有响应，请在登录页手动继续。",
        }
    }
}

impl Pause {
    /// Why a background attempt was left to the user.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Challenge => "需要完成人机验证",
            Self::Verification => "需要输入邮箱或短信验证码",
            Self::Workspace => "需要选择工作区",
            Self::External => "需要在第三方页面登录",
            Self::Unfamiliar => "无法识别登录页",
            Self::Repeated => "登录页再次要求填写",
            Self::Stalled => "登录页没有响应",
        }
    }
}

/// Credentials were refused. Never retry them on our own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused(pub Field);

impl Refused {
    pub const fn text(self) -> &'static str {
        match self.0 {
            Field::Email => "登录页未接受此邮箱，已停止自动填写。",
            Field::Password => "登录页未接受密码，已停止自动填写。请核对后手动登录。",
            Field::Code => "登录页未接受验证码，已停止自动填写。请核对 2FA 密钥和本机时间。",
            Field::Consent => "授权确认未完成，已停止自动填写。请手动继续。",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// The current code is about to expire. Type the next one.
    AwaitCode,
    Fill(Field),
    Submit(Field),
    Pause(Pause),
    Stop(Refused),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Watch,
    Typed(Field, Duration),
    Sent(Field, Duration),
}

/// One login attempt. Each field is typed at most once.
#[derive(Debug, Default)]
pub struct Flow {
    used: Vec<Field>,
    phase: Phase,
    started: Duration,
    unfamiliar: Option<Duration>,
    stopped: Option<Refused>,
}

fn view(page: &Page) -> View {
    let mut parts = page.path.split('/').filter(|part| !part.is_empty());
    let first = parts.next().unwrap_or_default();
    if page.challenge {
        View::Manual(Pause::Challenge)
    } else if !page.ready {
        View::Loading
    } else if first == "email-verification" {
        View::Manual(Pause::Verification)
    } else if page.password {
        // Sign-up and reset pages also show a password box.
        if first == "log-in" || first == "login" {
            View::Form(Field::Password)
        } else {
            View::Unfamiliar
        }
    } else if page.code {
        // SMS, email and push challenges need a code this device cannot compute.
        let other = page.path.split(['/', '-', '_']).any(|part| {
            matches!(
                part,
                "sms" | "email" | "push" | "phone" | "whatsapp" | "recovery"
            )
        });
        if first == "mfa-challenge" && !other {
            View::Form(Field::Code)
        } else {
            View::Manual(Pause::Verification)
        }
    } else if page.email && matches!(first, "log-in" | "login" | "log-in-or-create-account") {
        View::Form(Field::Email)
    } else if first == "sign-in-with-chatgpt" || first == "workspace" {
        if page.choice || !page.path.trim_end_matches('/').ends_with("/codex/consent") {
            View::Manual(Pause::Workspace)
        } else if page.consent {
            View::Form(Field::Consent)
        } else {
            View::Unfamiliar
        }
    } else {
        View::Unfamiliar
    }
}

impl Flow {
    /// `at` is monotonic time since the flow began. `code_life` is how long the
    /// current one-time code stays valid.
    pub fn next(&mut self, page: &Page, at: Duration, code_life: Duration) -> Step {
        if let Some(reason) = self.stopped {
            return Step::Stop(reason);
        }
        let view = view(page);
        if view != View::Unfamiliar {
            self.unfamiliar = None;
        }
        match view {
            // Keep the phase: a rejected form can return after a reload.
            View::Loading => Step::Wait,
            View::Manual(reason) => Step::Pause(reason),
            View::Unfamiliar => {
                let since = *self.unfamiliar.get_or_insert(at);
                if at.saturating_sub(since) < UNFAMILIAR {
                    Step::Wait
                } else {
                    Step::Pause(Pause::Unfamiliar)
                }
            }
            View::Form(field) => self.form(field, page, at, code_life),
        }
    }

    /// The host could not act because the page changed or its button was still
    /// disabled. Nothing reached the site, so the same step may run again.
    pub fn missed(&mut self, step: Step) {
        match (step, self.phase) {
            (Step::Fill(field), Phase::Typed(current, _)) if current == field => {
                self.used.retain(|used| *used != field);
                self.phase = Phase::Watch;
            }
            (Step::Submit(field), Phase::Sent(current, at)) if current == field => {
                self.phase = Phase::Typed(field, at);
            }
            _ => {}
        }
    }

    fn form(&mut self, field: Field, page: &Page, at: Duration, code_life: Duration) -> Step {
        match self.phase {
            Phase::Typed(current, since) if current == field => {
                if at.saturating_sub(since) < SETTLE {
                    return Step::Wait;
                }
                if at.saturating_sub(self.started) >= SUBMIT {
                    return Step::Pause(Pause::Stalled);
                }
                self.phase = Phase::Sent(field, at);
                return Step::Submit(field);
            }
            Phase::Sent(current, since) if current == field => {
                if page.error {
                    let reason = Refused(field);
                    self.stopped = Some(reason);
                    return Step::Stop(reason);
                }
                return if at.saturating_sub(since) < SUBMIT {
                    Step::Wait
                } else {
                    Step::Pause(Pause::Stalled)
                };
            }
            _ => self.phase = Phase::Watch,
        }
        if self.used.contains(&field) {
            return Step::Pause(Pause::Repeated);
        }
        if field == Field::Code && code_life < MIN_CODE_LIFE {
            return Step::AwaitCode;
        }
        self.used.push(field);
        self.started = at;
        if field == Field::Consent {
            self.phase = Phase::Sent(field, at);
            Step::Submit(field)
        } else {
            self.phase = Phase::Typed(field, at);
            Step::Fill(field)
        }
    }
}

/// Shared by every script, so a page can only be acted on under the same rules
/// that recognized it.
const FIND: &str = r#"
const seen = e => {
  const r = e.getBoundingClientRect(), s = getComputedStyle(e);
  return r.width > 1 && r.height > 1 && s.visibility === 'visible' && s.display !== 'none' && s.opacity !== '0';
};
const all = q => [...document.querySelectorAll(q)].filter(seen);
const only = list => list.length === 1 ? list[0] : null;
const open = e => !e.readOnly && !e.disabled;
const inputs = {
  email: () => only(all('input[type=email],input[name=email],input[name=username]').filter(open)),
  password: () => only(all('input[type=password]').filter(e => open(e) && e.autocomplete !== 'new-password')),
  code: () => only(all('input[name=code],input[autocomplete="one-time-code"]').filter(open)),
};
const submits = form => [...form.querySelectorAll('button,input[type=submit]')].filter(e => e.type === 'submit' && seen(e));
const button = (field, input) => {
  if (field === 'consent') return only([...document.forms].flatMap(submits));
  const list = input && input.form ? submits(input.form) : [];
  return list.find(e => e.name === 'intent' && e.value === field) || only(list)
    || list.find(e => e.name === 'intent' && e.value === 'validate') || null;
};
"#;

fn script(origin: &str, body: &str) -> String {
    let origin = serde_json::Value::from(origin);
    format!("(() => {{ 'use strict'; try {{ if (location.origin !== {origin}) return null; {FIND} {body} }} catch (_) {{ return null; }} }})()")
}

/// Evaluates to a `Page`, or null outside the login origin.
pub fn probe(origin: &str) -> String {
    script(
        origin,
        r#"
const frames = all('iframe').filter(e => {
  const r = e.getBoundingClientRect();
  if (r.width < 40 || r.height < 40) return false;
  try {
    const host = new URL(e.src).hostname;
    return /(^|\.)(challenges\.cloudflare\.com|arkoselabs\.com|funcaptcha\.com|hcaptcha\.com|recaptcha\.net)$/.test(host)
      || (/(^|\.)google\.com$/.test(host) && e.src.includes('/recaptcha/'));
  } catch (_) { return false; }
});
return {
  ready: document.readyState !== 'loading',
  path: location.pathname,
  email: !!inputs.email(), password: !!inputs.password(), code: !!inputs.code(),
  choice: all('select,input[type=radio],[role=radio],[role=listbox],[role=combobox],[aria-haspopup=listbox]').length > 0,
  consent: !!button('consent'),
  challenge: frames.length > 0 || all('#challenge-form,#challenge-stage,#challenge-running').length > 0,
  error: all('[aria-invalid=true]').length > 0 || all('[role=alert]').some(e => e.textContent.trim() !== ''),
};"#,
    )
}

/// Type into the page that was probed. Evaluates to true once the value is set.
pub fn fill(origin: &str, path: &str, field: Field, value: &str) -> zeroize::Zeroizing<String> {
    use zeroize::Zeroizing;
    let quoted = Zeroizing::new(serde_json::to_string(value).unwrap_or_default());
    // React listens on the prototype setter, so assigning .value is not enough.
    let body = Zeroizing::new(format!(
        r#"if (location.pathname !== {path}) return false;
const input = inputs[{name}]();
if (!input) return false;
input.focus();
Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, {value});
input.dispatchEvent(new Event('input', {{ bubbles: true }}));
input.dispatchEvent(new Event('change', {{ bubbles: true }}));
return true;"#,
        path = serde_json::Value::from(path),
        name = serde_json::Value::from(field.name()),
        value = *quoted,
    ));
    Zeroizing::new(script(origin, &body))
}

/// Press the form's own button. Evaluates to true when it was pressed.
pub fn submit(origin: &str, path: &str, field: Field) -> String {
    script(
        origin,
        &format!(
            r#"if (location.pathname !== {path}) return false;
const name = {name};
const input = name === 'consent' ? null : inputs[name]();
if (name !== 'consent' && (!input || !input.value)) return false;
const target = button(name, input);
if (!target || target.disabled) return false;
target.click();
return true;"#,
            path = serde_json::Value::from(path),
            name = serde_json::Value::from(field.name()),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIFE: Duration = Duration::from_secs(20);
    fn page(path: &str) -> Page {
        Page {
            ready: true,
            path: path.into(),
            ..Default::default()
        }
    }
    fn email() -> Page {
        Page {
            email: true,
            ..page("/log-in")
        }
    }
    fn password() -> Page {
        Page {
            password: true,
            ..page("/log-in/password")
        }
    }
    fn code() -> Page {
        Page {
            code: true,
            ..page("/mfa-challenge/0123")
        }
    }
    fn consent() -> Page {
        Page {
            consent: true,
            ..page("/sign-in-with-chatgpt/codex/consent")
        }
    }
    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn fills_each_known_page_once_and_then_confirms() {
        let mut flow = Flow::default();
        let mut now = 0;
        assert_eq!(flow.next(&Page::default(), at(0), LIFE), Step::Wait);
        for (page, field) in [
            (email(), Field::Email),
            (password(), Field::Password),
            (code(), Field::Code),
        ] {
            now += 1000;
            assert_eq!(flow.next(&page, at(now), LIFE), Step::Fill(field));
            assert_eq!(flow.next(&page, at(now + 200), LIFE), Step::Wait);
            assert_eq!(flow.next(&page, at(now + 400), LIFE), Step::Submit(field));
            assert_eq!(flow.next(&page, at(now + 600), LIFE), Step::Wait);
        }
        now += 1000;
        assert_eq!(
            flow.next(&consent(), at(now), LIFE),
            Step::Submit(Field::Consent)
        );
        assert_eq!(flow.next(&consent(), at(now + 200), LIFE), Step::Wait);
    }

    #[test]
    fn refused_credentials_are_never_retried() {
        for (page, field) in [
            (email(), Field::Email),
            (password(), Field::Password),
            (code(), Field::Code),
        ] {
            let mut flow = Flow::default();
            // Errors that were already on the page do not judge our input.
            let failed = Page {
                error: true,
                ..page.clone()
            };
            assert_eq!(flow.next(&failed, at(0), LIFE), Step::Fill(field));
            assert_eq!(flow.next(&failed, at(400), LIFE), Step::Submit(field));
            assert_eq!(flow.next(&Page::default(), at(600), LIFE), Step::Wait);
            let stop = Step::Stop(Refused(field));
            assert_eq!(flow.next(&failed, at(800), LIFE), stop);
            assert_eq!(flow.next(&page, at(60_000), LIFE), stop);
            assert_eq!(flow.next(&consent(), at(60_000), LIFE), stop);
        }
        // Going back to a used page asks the user, even without an error.
        let mut flow = Flow::default();
        flow.next(&email(), at(0), LIFE);
        flow.next(&email(), at(400), LIFE);
        assert_eq!(
            flow.next(&password(), at(800), LIFE),
            Step::Fill(Field::Password)
        );
        assert_eq!(
            flow.next(&email(), at(1200), LIFE),
            Step::Pause(Pause::Repeated)
        );
    }

    #[test]
    fn user_steps_pause_and_the_next_page_resumes() {
        let mut flow = Flow::default();
        let check = Page {
            challenge: true,
            ..email()
        };
        assert_eq!(
            flow.next(&check, at(0), LIFE),
            Step::Pause(Pause::Challenge)
        );
        assert_eq!(flow.next(&email(), at(200), LIFE), Step::Fill(Field::Email));
        flow.next(&email(), at(600), LIFE);
        for path in [
            "/email-verification",
            "/mfa-challenge/sms",
            "/mfa-challenge/email-otp",
            "/phone-verification",
        ] {
            let page = Page {
                code: true,
                ..page(path)
            };
            assert_eq!(
                flow.next(&page, at(800), LIFE),
                Step::Pause(Pause::Verification),
                "{path}"
            );
        }
        assert_eq!(
            flow.next(&password(), at(1000), LIFE),
            Step::Fill(Field::Password)
        );
    }

    #[test]
    fn workspace_choices_and_other_password_forms_stay_manual() {
        let mut flow = Flow::default();
        for page in [
            Page {
                choice: true,
                ..consent()
            },
            Page {
                consent: true,
                ..page("/sign-in-with-chatgpt/codex/organization")
            },
            Page {
                consent: true,
                ..page("/workspace")
            },
        ] {
            assert_eq!(flow.next(&page, at(0), LIFE), Step::Pause(Pause::Workspace));
        }
        for path in ["/create-account/password", "/reset-password/new-password"] {
            let mut flow = Flow::default();
            let page = Page {
                password: true,
                ..page(path)
            };
            assert_eq!(flow.next(&page, at(0), LIFE), Step::Wait);
            assert_eq!(flow.next(&page, at(7_900), LIFE), Step::Wait);
            assert_eq!(
                flow.next(&page, at(8_000), LIFE),
                Step::Pause(Pause::Unfamiliar)
            );
        }
    }

    #[test]
    fn expiring_codes_and_unanswered_forms_wait() {
        let mut flow = Flow::default();
        assert_eq!(flow.next(&code(), at(0), at(4_000)), Step::AwaitCode);
        assert_eq!(flow.next(&code(), at(5_000), LIFE), Step::Fill(Field::Code));
        // Submission still happens when the code crosses the threshold.
        assert_eq!(
            flow.next(&code(), at(5_400), at(1_000)),
            Step::Submit(Field::Code)
        );
        assert_eq!(flow.next(&code(), at(20_000), LIFE), Step::Wait);
        assert_eq!(
            flow.next(&code(), at(20_400), LIFE),
            Step::Pause(Pause::Stalled)
        );
    }

    #[test]
    fn only_steps_that_reached_the_page_count() {
        let mut flow = Flow::default();
        let fill = flow.next(&password(), at(0), LIFE);
        flow.missed(fill);
        assert_eq!(flow.next(&password(), at(200), LIFE), fill);
        let submit = flow.next(&password(), at(600), LIFE);
        assert_eq!(submit, Step::Submit(Field::Password));
        flow.missed(submit);
        assert_eq!(flow.next(&password(), at(800), LIFE), Step::Wait);
        assert_eq!(flow.next(&password(), at(1_000), LIFE), submit);
        flow.missed(submit);
        assert_eq!(
            flow.next(&password(), at(15_200), LIFE),
            Step::Pause(Pause::Stalled)
        );
    }

    #[test]
    fn scripts_quote_every_value() {
        let text = fill(
            ORIGIN,
            "/log-in/\"x",
            Field::Password,
            "a\"b\\c\n</script>${1}",
        );
        assert!(text.contains(r#""a\"b\\c\n</script>${1}""#));
        assert!(text.contains(r#""/log-in/\"x""#));
        assert!(text.contains(r#"location.origin !== "https://auth.openai.com""#));
        assert!(!probe(ORIGIN).contains(".value,"));
        assert!(submit(ORIGIN, "/log-in", Field::Email).contains("const name = \"email\""));
    }
}
