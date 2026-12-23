use std::collections::{HashMap, HashSet};

use ardia_engine::{BrowserEngine, EngineTabId};
use ardia_state::{BrowserState, TabId, WindowId};
use ardia_state::windows::ToastKind;
use ardia_ui::i18n::t;
use serde_json::{Value, json};

use crate::coordinator::AppCoordinator;

const OWNER: &str = "ardia-user-agent";
const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_4 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.4 Mobile/15E148 Safari/604.1";
const IPAD_MINI: &str = "Mozilla/5.0 (iPad; CPU OS 18_4 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.4 Mobile/15E148 Safari/604.1";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Default,
    IPhone,
    IPadMini,
    Custom(String),
}

impl Choice {
    fn key(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::IPhone => "iphone",
            Self::IPadMini => "ipad-mini",
            Self::Custom(_) => "custom",
        }
    }

    fn value(&self) -> &str {
        match self {
            Self::Default => "",
            Self::IPhone => IPHONE,
            Self::IPadMini => IPAD_MINI,
            Self::Custom(value) => value,
        }
    }

    fn parameters(&self) -> Value {
        match self {
            Self::IPhone => json!({"userAgent": self.value(), "platform": "iPhone"}),
            Self::IPadMini => json!({"userAgent": self.value(), "platform": "iPad"}),
            _ => json!({"userAgent": self.value()}),
        }
    }

    fn custom(value: String) -> Option<Self> {
        let value = value.trim();
        (!value.is_empty()
            && value.len() <= 4096
            && value.bytes().all(|b| (32..=126).contains(&b)))
            .then(|| Self::Custom(value.to_owned()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    WebKit(u64),
    Chromium(EngineTabId),
}

#[derive(Clone, Debug)]
struct Session {
    id: i64,
    profile: String,
}

#[derive(Clone, Debug)]
struct Applied {
    page: Page,
    choice: Choice,
    session: Option<Session>,
}

#[derive(Default)]
pub(crate) struct UserAgents {
    applied: HashMap<TabId, Applied>,
    pending: HashSet<TabId>,
}

async fn close(engine: &dyn BrowserEngine, session: &Session) -> bool {
    engine.call_service(
        "ac_cli_devtools_close",
        &session.profile,
        &json!({"session": session.id, "owner": OWNER}).to_string(),
    ).await.is_ok()
}

impl AppCoordinator {
    fn ua_page(&self, tab: &TabId) -> Option<Page> {
        if self.runs_in_webkit(tab) {
            crate::webkit::page::generation(tab).map(Page::WebKit)
        } else {
            self.engine_tab(tab).map(Page::Chromium)
        }
    }

    pub(crate) fn can_select_user_agent(&self, tab: &TabId) -> bool {
        let state = self.store().snapshot();
        state.tab(tab.as_str()).is_some_and(|listed| {
            (listed.url.starts_with("https://") || listed.url.starts_with("http://"))
                && (self.runs_in_webkit(tab) || !listed.is_incognito())
                && self.ua_page(tab).is_some()
                && !self.user_agents.lock().pending.contains(tab)
        })
    }

    pub(crate) fn user_agent_choice(&self, tab: &TabId) -> &'static str {
        let page = self.ua_page(tab);
        self.user_agents.lock().applied.get(tab)
            .filter(|entry| Some(&entry.page) == page.as_ref())
            .map_or("default", |entry| entry.choice.key())
    }

    fn ua_changed(&self) {
        self.note_menu_change();
        self.mark_dirty();
    }

    fn ua_error(&self, window: WindowId) {
        self.notify_window(window, ToastKind::Error, t("Could not change the user agent for this tab.").to_owned());
    }

    pub(crate) fn select_user_agent(
        &self,
        window: WindowId,
        tab: TabId,
        arg: Option<&str>,
    ) -> Result<(), String> {
        if !self.can_select_user_agent(&tab) {
            self.ua_error(window);
            return Err("no eligible user agent page".to_owned());
        }
        let page = self.ua_page(&tab).ok_or("no page")?;
        let choice = match arg {
            Some("default") => Choice::Default,
            Some("iphone") => Choice::IPhone,
            Some("ipad-mini") => Choice::IPadMini,
            Some("custom") => {
                let initial = self.user_agents.lock().applied.get(&tab)
                    .filter(|entry| entry.page == page)
                    .map(|entry| entry.choice.value().to_owned()).unwrap_or_default();
                let prompt = ardia_engine::macos::dialogs::Alert::prompt(
                    t("Custom User Agent"),
                    t("Enter a user agent for this tab. The page will reload."),
                    &initial,
                    "Mozilla/5.0 ...",
                    t("Apply"),
                );
                let parent = self.engine_window(&window)
                    .and_then(|id| self.engine()?.native_window_handle(id).ok());
                let reply = prompt.show(parent.as_ref());
                let weak = self.weak();
                self.spawn(async move {
                    let Some(text) = reply.await.ok().filter(|r| r.chose(0))
                        .and_then(|r| r.entered_text().map(str::to_owned)) else { return; };
                    let Some(app) = weak.upgrade() else { return; };
                    let Some(choice) = Choice::custom(text) else {
                        app.notify_window(window, ToastKind::Error, t("Enter a valid user agent.").to_owned());
                        return;
                    };
                    app.apply_user_agent(window, tab, page, choice);
                });
                return Ok(());
            }
            _ => return Err("unknown user agent".to_owned()),
        };
        self.apply_user_agent(window, tab, page, choice);
        Ok(())
    }

    fn apply_user_agent(&self, window: WindowId, tab: TabId, page: Page, choice: Choice) {
        if self.ua_page(&tab).as_ref() != Some(&page) || !self.can_select_user_agent(&tab) {
            self.ua_error(window);
            return;
        }
        let prior = self.user_agents.lock().applied.get(&tab).cloned()
            .filter(|entry| entry.page == page);
        if prior.as_ref().map_or(Choice::Default, |entry| entry.choice.clone()) == choice {
            return;
        }
        if let Page::WebKit(_) = page {
            if !crate::webkit::page::set_user_agent(
                &tab,
                (choice != Choice::Default).then(|| choice.value()),
            ) {
                self.ua_error(window);
                return;
            }
            self.record_user_agent(tab.clone(), page, choice, None);
            self.note_reload(&tab);
            crate::webkit::page::reload(&tab, false);
            self.reload_accepted(&tab);
            return;
        }
        let Page::Chromium(engine_tab) = page else { return; };
        let (Some(engine), Some(target)) =
            (self.engine(), crate::control_ops::tab_engine::engine_tab(self, &tab))
        else {
            self.ua_error(window);
            return;
        };
        if !self.user_agents.lock().pending.insert(tab.clone()) {
            return;
        }
        self.ua_changed();
        let weak = self.weak();
        self.spawn(async move {
            let prior_session = prior.and_then(|entry| entry.session);
            let mut newly_opened = false;
            let losses = crate::control_ops::devtools::losses();
            let session = if let Some(session) = prior_session {
                Some(session)
            } else if choice == Choice::Default {
                None
            } else {
                let args = json!({"tab": target.chrome_tab, "scope": "full", "owner": OWNER, "localFiles": false});
                let opened = engine.call_service("ac_cli_devtools_open", &target.profile, &args.to_string()).await;
                newly_opened = true;
                opened.ok()
                    .and_then(|reply| reply.get("session").and_then(Value::as_i64))
                    .filter(|id| *id > 0)
                    .map(|id| Session { id, profile: target.profile.clone() })
            };
            let mut ok = false;
            if let Some(session) = &session {
                let args = json!({"session": session.id, "owner": OWNER,
                    "method": "Emulation.setUserAgentOverride", "params": choice.parameters()});
                ok = engine.call_service("ac_cli_devtools_send", &session.profile, &args.to_string()).await.is_ok();
                if ok && newly_opened {
                    ok = crate::control_ops::devtools::opened_alive(
                        engine.as_ref(), session.id, OWNER, &session.profile, losses
                    ).await;
                }
                if (ok && choice == Choice::Default) || (!ok && newly_opened) {
                    let closed = close(engine.as_ref(), session).await;
                    if !closed {
                        ok = false;
                    }
                }
            }
            let Some(app) = weak.upgrade() else {
                if ok && choice != Choice::Default {
                    if let Some(session) = &session { close(engine.as_ref(), session).await; }
                }
                return;
            };
            app.user_agents.lock().pending.remove(&tab);
            if app.store().snapshot().tab(tab.as_str()).is_none()
                || app.ua_page(&tab) != Some(Page::Chromium(engine_tab))
            {
                if let Some(session) = &session { close(engine.as_ref(), session).await; }
                app.ua_changed();
                return;
            }
            if ok && !newly_opened && choice != Choice::Default {
                ok = app.user_agents.lock().applied.get(&tab).and_then(|entry| entry.session.as_ref())
                    .zip(session.as_ref()).is_some_and(|(current, sent)| current.id == sent.id);
            }
            if ok {
                let session = if choice == Choice::Default { None } else { session };
                app.record_user_agent(tab.clone(), Page::Chromium(engine_tab), choice, session);
                app.note_reload(&tab);
                if engine.reload(engine_tab).is_ok() {
                    app.reload_accepted(&tab);
                } else {
                    app.notify_window(window, ToastKind::Error,
                        t("The user agent was changed, but the page could not reload.").to_owned());
                }
            } else {
                app.ua_changed();
                app.ua_error(window);
            }
        });
    }

    fn record_user_agent(&self, tab: TabId, page: Page, choice: Choice, session: Option<Session>) {
        let mut agents = self.user_agents.lock();
        if choice == Choice::Default {
            agents.applied.remove(&tab);
        } else {
            agents.applied.insert(tab, Applied { page, choice, session });
        }
        drop(agents);
        self.ua_changed();
    }

    pub(crate) fn user_agent_event(&self, value: &Value) -> bool {
        let Some(id) = value.get("session").and_then(Value::as_i64) else { return false; };
        let mut agents = self.user_agents.lock();
        let tab = agents.applied.iter().find_map(|(tab, entry)| {
            entry.session.as_ref().filter(|s| s.id == id).map(|_| tab.clone())
        });
        let Some(tab) = tab else { return false; };
        let closed = value.get("closed").is_some();
        if closed {
            agents.applied.remove(&tab);
        }
        drop(agents);
        if closed { self.ua_changed(); }
        true
    }

    pub(crate) fn prune_user_agents(&self, state: &BrowserState) {
        let tabs: Vec<TabId> = self.user_agents.lock().applied.keys().cloned().collect();
        for tab in tabs {
            let page = state.tab(tab.as_str()).and_then(|_| self.ua_page(&tab));
            let stale = self.user_agents.lock().applied.get(&tab)
                .is_some_and(|entry| Some(&entry.page) != page.as_ref());
            if stale {
                self.release_user_agent_for_sleep(&tab);
            }
        }
    }

    pub(crate) fn release_user_agent_for_sleep(&self, tab: &TabId) -> bool {
        let mut agents = self.user_agents.lock();
        if agents.pending.contains(tab) { return true; }
        let Some(entry) = agents.applied.get(tab).cloned() else { return false; };
        let Some(session) = entry.session else {
            agents.applied.remove(tab);
            drop(agents);
            self.ua_changed();
            return false;
        };
        let Some(engine) = self.engine() else { return false; };
        agents.pending.insert(tab.clone());
        drop(agents);
        self.ua_changed();
        let tab = tab.clone();
        let weak = self.weak();
        self.spawn(async move {
            let _ = close(engine.as_ref(), &session).await;
            if let Some(app) = weak.upgrade() {
                let mut agents = app.user_agents.lock();
                agents.pending.remove(&tab);
                if agents.applied.get(&tab).and_then(|entry| entry.session.as_ref())
                    .is_some_and(|current| current.id == session.id)
                {
                    agents.applied.remove(&tab);
                }
                drop(agents);
                app.ua_changed();
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_custom_are_valid_header_values() {
        assert!(Choice::IPhone.value().contains("iPhone OS 18_4"));
        assert!(Choice::IPadMini.value().contains("iPad; CPU OS 18_4"));
        assert_eq!(Choice::Default.parameters(), json!({"userAgent": ""}));
        assert_eq!(Choice::IPhone.parameters()["platform"], "iPhone");
        assert_eq!(Choice::IPadMini.parameters()["platform"], "iPad");
        assert_eq!(Choice::custom("  test-agent/1.0 ".to_owned()).unwrap().value(), "test-agent/1.0");
        assert!(Choice::custom("bad\r\nheader".to_owned()).is_none());
        assert!(Choice::custom("  ".to_owned()).is_none());
    }
}
