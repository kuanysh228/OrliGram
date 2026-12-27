//! Several accounts in one process. Every account is a profile of its own
//! (session, database, passcode, drafts) with its own connection. Only the
//! open one fills the window; the others just listen, so that their new
//! messages raise notifications and counters. `accounts.json` in the first
//! account's config folder says which is which.
//!
//! A task started for one account must never end up acting for another after
//! a switch: `bound` pins `tg()` inside it, and `run` drops the results that
//! come back once the window shows somebody else.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use oxigram_core::tg::Telegram;
use oxigram_core::tr;
use serde::{Deserialize, Serialize};
use slint::{ModelRc, SharedString, VecModel};

use crate::{AccountItem, AppWindow, RUNTIME, run, tg, ui, with_app};

const FILE: &str = "accounts.json";
const SUBDIR: &str = "accounts";
/// A background account that cannot connect tries again this often.
const RETRY: Duration = Duration::from_secs(30);

tokio::task_local! {
    /// The account a task belongs to.
    pub static ACCOUNT: &'static Telegram;
}

static ACTIVE: RwLock<Option<(u32, &'static Telegram)>> = RwLock::new(None);
/// Bumped on every switch.
static EPOCH: AtomicU64 = AtomicU64::new(0);

struct Session {
    tg: &'static Telegram,
    name: String,
    /// Notifications since the account was last open.
    unread: u32,
}

/// Every account's connection, for tasks and notifications off the UI thread.
static SESSIONS: Mutex<Option<HashMap<u32, Session>>> = Mutex::new(None);

fn sessions<R>(f: impl FnOnce(&mut HashMap<u32, Session>) -> R) -> R {
    let mut slot = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    f(slot.get_or_insert_with(HashMap::new))
}

/// The account on screen.
pub fn active() -> &'static Telegram {
    ACTIVE.read().unwrap_or_else(|e| e.into_inner()).expect("set in main").1
}

pub fn is_active(id: u32) -> bool {
    ACTIVE.read().unwrap_or_else(|e| e.into_inner()).is_some_and(|(active, _)| active == id)
}

fn activate(id: u32, account: &'static Telegram) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = Some((id, account));
    EPOCH.fetch_add(1, Ordering::SeqCst);
}

pub fn epoch() -> u64 {
    EPOCH.load(Ordering::SeqCst)
}

/// Keeps a task on the account it was started for.
pub fn bound<F: Future>(work: F) -> impl Future<Output = F::Output> {
    ACCOUNT.scope(tg(), work)
}

/// Lives as long as the process: tasks hold on to it across switches.
fn open(dirs: Dirs) -> &'static Telegram {
    Box::leak(Box::new(Telegram::new(dirs.config, dirs.data, dirs.cache.join("media"))))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Account {
    id: u32,
    /// Empty until the account has signed in once.
    name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
struct Registry {
    active: u32,
    /// Ids are never reused.
    next: u32,
    list: Vec<Account>,
    /// Folders to delete at the next start, when nothing holds them open.
    removed: Vec<u32>,
}

impl Default for Registry {
    fn default() -> Self {
        Self { active: 0, next: 1, list: vec![Account::default()], removed: Vec::new() }
    }
}

impl Registry {
    fn load(base: &Path) -> Self {
        let mut registry: Self = std::fs::read(base.join(FILE))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        if !registry.list.iter().any(|a| a.id == 0) {
            registry.list.insert(0, Account::default());
        }
        if !registry.list.iter().any(|a| a.id == registry.active) {
            registry.active = 0;
        }
        registry
    }

    fn save(&self, base: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(base)?;
        let raw = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let partial = base.join(format!("{FILE}.tmp"));
        std::fs::write(&partial, raw)?;
        std::fs::rename(partial, base.join(FILE))
    }

    fn add(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        self.list.push(Account { id, name: String::new() });
        id
    }

    /// Moves to `target`. An account left signed out is dropped from the list
    /// (the first one only loses its name: its folders are the app's own).
    fn switch(&mut self, target: u32, signed_out: bool) {
        let left = self.active;
        self.active = target;
        if !signed_out || left == target {
            return;
        }
        if left == 0 {
            if let Some(first) = self.list.iter_mut().find(|a| a.id == 0) {
                first.name.clear();
            }
        } else {
            self.list.retain(|a| a.id != left);
            self.removed.push(left);
        }
    }
}

/// The three folders of one profile.
#[derive(Clone)]
pub struct Dirs {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Dirs {
    fn of(&self, id: u32) -> Dirs {
        if id == 0 {
            return self.clone();
        }
        let sub = |dir: &Path| dir.join(SUBDIR).join(id.to_string());
        Dirs { config: sub(&self.config), data: sub(&self.data), cache: sub(&self.cache) }
    }
}

struct State {
    /// The first account's folders.
    base: Dirs,
    registry: Registry,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Reads the registry, deletes the folders of dropped accounts and opens
/// every account. Returns the active one's config folder. Call once, after
/// the single-copy claim.
pub fn init(base: Dirs) -> PathBuf {
    let mut registry = Registry::load(&base.config);
    if !registry.removed.is_empty() {
        for id in std::mem::take(&mut registry.removed) {
            if id == 0 {
                continue;
            }
            let gone = base.of(id);
            for dir in [gone.config, gone.data, gone.cache] {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        let _ = registry.save(&base.config);
    }
    for account in &registry.list {
        let telegram = open(base.of(account.id));
        sessions(|all| {
            all.insert(account.id, Session { tg: telegram, name: account.name.clone(), unread: 0 })
        });
        if account.id == registry.active {
            activate(account.id, telegram);
        }
    }
    let folder = base.of(registry.active).config;
    STATE.with(|s| *s.borrow_mut() = Some(State { base, registry }));
    folder
}

/// Notifications and connections of the background accounts. Call once the
/// runtime and the notifier are ready.
pub fn start() {
    let all: Vec<(u32, &'static Telegram)> = sessions(|all| all.iter().map(|(id, s)| (*id, s.tg)).collect());
    for (id, account) in all {
        crate::notify::attach(&account.ui, id);
        if !is_active(id) {
            listen(account);
        }
    }
}

/// Connects an account nobody is looking at. Signed in and unlocked, it then
/// receives updates on its own; no dialogs, history or media are loaded.
fn listen(account: &'static Telegram) {
    let Some(runtime) = RUNTIME.get() else { return };
    runtime.spawn(ACCOUNT.scope(account, async move {
        while account.state().await.is_err() {
            tokio::time::sleep(RETRY).await;
        }
    }));
}

/// The account's name in a notification title; none while there is only one.
pub fn label(id: u32) -> Option<String> {
    sessions(|all| {
        if all.len() < 2 {
            return None;
        }
        all.get(&id).map(|s| s.name.clone()).filter(|name| !name.is_empty())
    })
}

pub fn session(id: u32) -> Option<&'static Telegram> {
    sessions(|all| all.get(&id).map(|s| s.tg))
}

/// A background account got a message worth a notification.
pub fn count_unread(id: u32) {
    if is_active(id) {
        return;
    }
    sessions(|all| {
        if let Some(session) = all.get_mut(&id) {
            session.unread += 1;
        }
    });
    let _ = slint::invoke_from_event_loop(|| {
        if let Some(window) = ui() {
            show(&window);
        }
    });
}

fn others() -> Vec<&'static Telegram> {
    sessions(|all| all.iter().filter(|(id, _)| !is_active(**id)).map(|(_, s)| s.tg).collect())
}

/// Locks every background account that has a passcode.
pub fn lock_others() {
    let Some(runtime) = RUNTIME.get() else { return };
    for account in others() {
        if account.passcode_on() && !account.is_locked() {
            runtime.spawn(async move {
                let _ = account.lock().await;
                // Locking drops the one media key: give the open account its own back.
                active().apply_media_key();
            });
        }
    }
}

pub fn any_unlocked_passcode() -> bool {
    sessions(|all| all.values().any(|s| s.tg.passcode_on() && !s.tg.is_locked()))
}

/// The proxy is the app's: every account goes through it.
pub fn share_proxy() {
    let Some(runtime) = RUNTIME.get() else { return };
    let config = active().proxy();
    for account in others() {
        let config = config.clone();
        runtime.spawn(async move {
            if account.set_proxy(config).await.is_ok() {
                listen(account);
            }
        });
    }
}

pub fn wire(window: &AppWindow) {
    window.on_switch_account(|id| switch(id.max(0) as u32));
    window.on_add_account(add);
    show(window);
}

/// Puts the list on screen.
pub fn show(window: &AppWindow) {
    let items = state(|s| {
        s.registry
            .list
            .iter()
            .enumerate()
            .map(|(at, account)| AccountItem {
                id: account.id as i32,
                name: if account.name.is_empty() {
                    tr!("Account {}", at + 1).into()
                } else {
                    account.name.as_str().into()
                },
                active: account.id == s.registry.active,
                unread: sessions(|all| all.get(&account.id).map_or(0, |a| a.unread)) as i32,
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    window.set_accounts(ModelRc::new(VecModel::from(items)));
}

/// Remembers the signed-in account's name for the list.
pub fn remember(name: &str) {
    state(|s| {
        let active = s.registry.active;
        sessions(|all| {
            if let Some(session) = all.get_mut(&active) {
                session.name = name.to_owned();
            }
        });
        if let Some(account) = s.registry.list.iter_mut().find(|a| a.id == active)
            && account.name != name
        {
            account.name = name.to_owned();
            let _ = s.registry.save(&s.base.config);
        }
    });
    if let Some(window) = ui() {
        show(&window);
    }
}

fn add() {
    let Some(Some((id, dirs))) = state(|s| {
        let mut registry = s.registry.clone();
        let id = registry.add();
        registry.save(&s.base.config).ok()?;
        s.registry = registry;
        Some((id, s.base.of(id)))
    }) else {
        return;
    };
    let folder = dirs.config.clone();
    // The API keys and the proxy go along, so only the sign-in is left.
    run(async move { tg().seed_profile(&folder).await }, move |_| {
        // Opened after seeding: the keys are read on creation.
        let account = open(dirs);
        crate::notify::attach(&account.ui, id);
        sessions(|all| all.insert(id, Session { tg: account, name: String::new(), unread: 0 }));
        switch(id);
    });
}

fn switch(target: u32) {
    let Some(window) = ui() else { return };
    let Some(account) = session(target) else { return };
    if is_active(target) {
        return;
    }
    // Their progress is on screen and nowhere else.
    if crate::sending::busy() || window.get_export_running() {
        crate::menus::toast(tr!("Wait until sending or export is finished"));
        return;
    }
    let stage = window.get_stage();
    let signed_out = ["keys", "phone", "code", "qr", "password"].contains(&stage.as_str());
    crate::drafts::save_now();
    let moved = state(|s| {
        let left = s.registry.active;
        let mut registry = s.registry.clone();
        registry.switch(target, signed_out);
        registry.save(&s.base.config).ok()?;
        s.registry = registry;
        Some((left, s.base.of(target).config, s.registry.list.iter().any(|a| a.id == left)))
    })
    .flatten();
    let Some((left, folder, kept)) = moved else { return };

    let old = active();
    old.ui.set_active_chat(None);
    activate(target, account);
    account.apply_media_key();
    sessions(|all| {
        if !kept {
            all.remove(&left);
        } else if signed_out && let Some(session) = all.get_mut(&left) {
            session.name.clear();
        }
        if let Some(session) = all.get_mut(&target) {
            session.unread = 0;
        }
    });
    reset_window(&window, folder);
    show(&window);
    crate::login_step(async { tg().state().await });
}

/// Everything on screen and in memory that belonged to the account left.
fn reset_window(window: &AppWindow, folder: PathBuf) {
    crate::audio::stop();
    crate::signin::left_qr();
    crate::menus::forget_session_check();
    // Downloads go on in their own account; only their rows are forgotten.
    crate::files::forget();
    crate::forget_view();
    crate::settings::set_account_dir(folder);
    crate::drafts::load();
    crate::hidden::reload(window);
    crate::folders::reset(window);
    with_app(|app| {
        app.me_id = 0;
        app.me_photo_id = None;
        app.history_loading = false;
        app.filter.clear();
        app.show_archive = false;
        app.export_peer = None;
        app.typing = crate::typing::Typing::default();
        app.members.set(None);
        app.emoji = Default::default();
        app.pending = None;
        app.online = true;
    });
    // `show_state` attaches the live events again once the account answers.
    window.set_stage("loading".into());
    window.set_error(SharedString::new());
    window.set_me_name(SharedString::new());
    window.set_me_phone(SharedString::new());
    window.set_web_open(false);
    window.set_reader_open(false);
    window.set_me_username(SharedString::new());
    window.set_me_has_photo(false);
    window.set_history_loading(false);
    window.set_online(true);
    window.set_info_loading(false);
    window.set_info_media_loading(false);
    window.set_poll_loading(false);
    window.set_passcode_busy(false);
    window.set_passcode_status(SharedString::new());
    window.set_contacts_open(false);
    window.set_poll_open(false);
    window.set_menu_open(false);
    window.set_saver_open(false);
    window.set_export_open(false);
    window.set_confirm_open(false);
    window.set_forward_open(false);
    window.set_picker_open(false);
    window.set_send_open(false);
    window.set_search_open(false);
    window.set_search_list_open(false);
    window.set_bot_menu_open(false);
    crate::passcode::refresh(window);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(registry: &Registry) -> Vec<u32> {
        registry.list.iter().map(|a| a.id).collect()
    }

    #[test]
    fn no_limit_and_ids_are_not_reused() {
        let mut registry = Registry::default();
        for _ in 0..10 {
            registry.add();
        }
        assert_eq!(registry.list.len(), 11);
        registry.switch(10, false);
        registry.switch(0, true);
        assert_eq!(registry.removed, vec![10]);
        assert_eq!(registry.add(), 11);
    }

    #[test]
    fn leaving_signed_out_drops_only_extra_accounts() {
        let mut registry = Registry::default();
        registry.list[0].name = "First".into();
        let id = registry.add();
        registry.switch(id, true);
        assert_eq!(ids(&registry), vec![0, id]);
        assert!(registry.list[0].name.is_empty());
        registry.switch(0, false);
        assert_eq!(ids(&registry), vec![0, id]);
    }

    #[test]
    fn init_deletes_dropped_folders_only() {
        let root = std::env::temp_dir().join(format!("oxigram-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let base = Dirs { config: root.join("config"), data: root.join("data"), cache: root.join("cache") };
        for id in [1, 2] {
            std::fs::create_dir_all(base.of(id).data).unwrap();
        }
        let mut registry = Registry::default();
        registry.add();
        registry.add();
        registry.switch(1, false);
        registry.switch(2, true);
        registry.save(&base.config).unwrap();

        let active = init(base.clone());
        assert_eq!(active, base.of(2).config);
        assert!(!base.of(1).data.exists());
        assert!(base.of(2).data.exists());

        // An unreadable list deletes nothing.
        std::fs::write(base.config.join(FILE), "broken").unwrap();
        assert_eq!(init(base.clone()), base.config);
        assert!(base.of(2).data.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_task_keeps_its_account_across_a_switch() {
        let root = std::env::temp_dir().join(format!("oxigram-bound-{}", std::process::id()));
        let dirs = |name: &str| Dirs { config: root.join(name), data: root.join(name), cache: root.join(name) };
        let (first, second) = (open(dirs("a")), open(dirs("b")));
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let seen = runtime.block_on(ACCOUNT.scope(first, async {
            tokio::task::yield_now().await;
            crate::tg()
        }));
        assert!(std::ptr::eq(seen, first));
        assert!(!std::ptr::eq(seen, second));
        let _ = std::fs::remove_dir_all(&root);
    }
}
