//! Chat folders (Telegram's dialog filters) as tabs above the chat list.
//! Same rules as `inFolder` in `src/lib/ipc.ts` of the WebView build; the
//! chosen tab is remembered in `native-folder` next to the settings.

use std::cell::RefCell;

use oxigram_core::chats::{self, Folder};
use oxigram_core::store::chats::DialogRow;
use oxigram_core::tr;
use slint::{ModelRc, VecModel};

use crate::{AppWindow, FolderTab, run, tg, ui, with_app};

const FILE: &str = "native-folder";
const ORDER_FILE: &str = "native-folder-order.json";

struct State {
    list: Vec<Folder>,
    /// Original server order so "Reset order" can restore it.
    server_order: Vec<i32>,
    /// 0 is "Все чаты".
    active: i32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { list: Vec::new(), server_order: Vec::new(), active: load_active() });
}

fn load_order() -> Vec<i32> {
    crate::settings::dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(ORDER_FILE)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_order(ids: &[i32]) {
    if let Some(dir) = crate::settings::dir()
        && let Ok(text) = serde_json::to_string(ids)
    {
        let _ = std::fs::write(dir.join(ORDER_FILE), text);
    }
}

fn clear_order() {
    if let Some(dir) = crate::settings::dir() {
        let _ = std::fs::remove_file(dir.join(ORDER_FILE));
    }
}

/// Reorders `folders` so IDs listed in `order` come first in that order.
/// Any folders not present in `order` keep their original relative order after.
pub fn apply_order(folders: &mut Vec<Folder>, order: &[i32]) {
    if order.is_empty() {
        return;
    }
    folders.sort_by_key(|f| order.iter().position(|&id| id == f.id).unwrap_or(usize::MAX));
}

fn load_active() -> i32 {
    crate::settings::dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(FILE)).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

fn save_active(id: i32) {
    if let Some(dir) = crate::settings::dir() {
        let _ = std::fs::write(dir.join(FILE), id.to_string());
    }
}

/// Whether a chat belongs to a folder.
pub fn in_folder(dialog: &DialogRow, folder: &Folder) -> bool {
    if folder.exclude.contains(&dialog.id) {
        return false;
    }
    if folder.include.contains(&dialog.id) {
        return true;
    }
    if folder.exclude_archived && dialog.archived {
        return false;
    }
    if folder.exclude_muted && dialog.muted {
        return false;
    }
    if folder.exclude_read && dialog.unread == 0 {
        return false;
    }
    match dialog.kind.as_str() {
        "user" if dialog.bot => folder.bots,
        "user" if dialog.contact => folder.contacts,
        "user" => folder.non_contacts,
        "group" => folder.groups,
        "channel" => folder.channels,
        _ => false,
    }
}

/// The folder whose chats the list shows now; none for "Все чаты" (or when
/// the remembered folder no longer exists).
fn with_active<R>(f: impl FnOnce(Option<&Folder>) -> R) -> R {
    STATE.with(|state| {
        let state = state.borrow();
        f(state.list.iter().find(|folder| folder.id == state.active))
    })
}

/// Whether the main list (not the archive, not a search) shows this chat.
pub fn keep(dialog: &DialogRow) -> bool {
    with_active(|folder| match folder {
        Some(folder) => in_folder(dialog, folder),
        None => !dialog.archived,
    })
}

/// "Все чаты" is the one showing, so the archive row belongs to the list.
pub fn is_all() -> bool {
    with_active(|folder| folder.is_none())
}

/// The column's picture for a folder: filled-icon commands, or the folder's own
/// emoji when there is no drawing for it (the commands are then empty).
fn icon(folder: &Folder) -> (&'static str, String) {
    const CHAT: &str = "M9 3C5 3 2 5.6 2 9c0 1.7.8 3.2 2 4.3L3 17l4-2.2c.6.1 1.3.2 2 .2 4 0 7-2.6 7-6s-3-6-7-6zM17.5 9.5c0 4.1-3.6 7-8 7.4 1.3 2 3.500 3.100 6 3.100.7 0 1.300-.1 2-.2l3.500 2-.8-3.200c1.100-1 1.800-2.400 1.800-3.900 0-2.400-1.800-4.400-4.500-5.200z";
    const UNREAD: &str = "M11 4C6 4 2 7.100 2 11c0 1.900 1 3.600 2.500 4.900L3.500 20l4.500-2.200c.9.2 1.9.2 3 .2 5 0 9-3.100 9-7h-1a4 4 0 0 1-4-6C13.700 4.400 12.400 4 11 4zM19 3a3 3 0 1 0 0 6 3 3 0 0 0 0-6z";
    const PERSON: &str = "M12 3a4.5 4.5 0 1 1 0 9 4.5 4.5 0 0 1 0-9zM12 13.500c5 0 8.500 2.800 8.500 7.500h-17c0-4.700 3.500-7.500 8.500-7.500z";
    const GROUP: &str = "M9 4a4 4 0 1 1 0 8 4 4 0 0 1 0-8zM9 13.500c4.500 0 7.500 2.500 7.500 6.500h-15c0-4 3-6.500 7.500-6.500zM17 5a3.500 3.500 0 1 1 0 7 3.500 3.500 0 0 1 0-7zM17 13.500c3.500 0 5.500 2.300 5.500 5.500H18c0-2.200-.9-4-2.500-5.300z";
    const CHANNEL: &str = "M3 9h4l11-5v16L7 15H3zM7 16h3l1.500 5h-3zM19.500 9a3 3 0 0 1 0 6z";
    const BOT: &str = "M11 2h2v4h-2zM7 6h10a5 5 0 0 1 5 5v4a5 5 0 0 1-5 5H7a5 5 0 0 1-5-5v-4a5 5 0 0 1 5-5zM8.500 11a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM15.500 11a2 2 0 1 0 0 4 2 2 0 0 0 0-4z";
    const STAR: &str = "M12 3l2.700 5.600 6.100.8-4.500 4.200 1.100 6-5.400-3-5.400 3 1.100-6L3.200 9.400l6.100-.8z";
    const WORK: &str = "M8 7V5a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2h-2V6h-4v1zM3 8h18v4H3zM3 13h18v7H3z";
    const HOME: &str = "M12 3l10 9h-3v9h-5v-6h-4v6H5v-9H2z";
    const BELL: &str = "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 19h4a2 2 0 0 1-4 0z";
    const FOLDER: &str = "M3 6a2 2 0 0 1 2-2h4l2 2.500h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
    let emoji = folder.emoticon.as_deref().unwrap_or("").trim_end_matches('\u{fe0f}');
    let drawn = match emoji {
        "💬" => CHAT,
        "✅" => UNREAD,
        "👤" => PERSON,
        "👥" => GROUP,
        "📢" => CHANNEL,
        "🤖" => BOT,
        "⭐" => STAR,
        "💼" => WORK,
        "🏠" => HOME,
        "🔔" => BELL,
        "📁" => FOLDER,
        // None chosen: go by what the folder collects.
        "" => match (folder.contacts || folder.non_contacts, folder.groups, folder.channels, folder.bots) {
            (true, false, false, false) => PERSON,
            (false, true, false, false) => GROUP,
            (false, false, true, false) => CHANNEL,
            (false, false, false, true) => BOT,
            _ => FOLDER,
        },
        _ => return ("", emoji.to_owned()),
    };
    (drawn, String::new())
}

/// "All Chats": two speech bubbles.
fn icon_of_all() -> &'static str {
    "M9 3C5 3 2 5.6 2 9c0 1.7.8 3.2 2 4.3L3 17l4-2.2c.6.1 1.3.2 2 .2 4 0 7-2.6 7-6s-3-6-7-6zM17.5 9.5c0 4.1-3.6 7-8 7.4 1.3 2 3.500 3.100 6 3.100.7 0 1.300-.1 2-.2l3.500 2-.8-3.200c1.100-1 1.800-2.400 1.800-3.900 0-2.400-1.800-4.400-4.500-5.200z"
}

/// Redraws the tabs and their unread counters (chats with unread messages,
/// not muted ones, as in the WebView build).
pub fn refresh_tabs(ui: &AppWindow, dialogs: &[DialogRow]) {
    let tabs: Vec<FolderTab> = STATE.with(|state| {
        let state = state.borrow();
        if state.list.is_empty() {
            return Vec::new();
        }
        let current = state.list.iter().any(|f| f.id == state.active);
        // Only the column counts "All Chats", as Telegram Desktop does.
        let all = dialogs.iter().filter(|d| d.unread > 0 && !d.muted && !d.archived).count();
        let mut tabs = vec![FolderTab {
            title: tr!("All Chats").into(),
            unread: if ui.get_folders_side() { all as i32 } else { 0 },
            on: !current,
            icon: icon_of_all().into(),
            emoji: Default::default(),
        }];
        for folder in &state.list {
            let unread = dialogs
                .iter()
                .filter(|d| d.unread > 0 && !d.muted && in_folder(d, folder))
                .count();
            tabs.push(FolderTab {
                title: folder.title.as_str().into(),
                unread: unread as i32,
                on: current && folder.id == state.active,
                icon: icon(folder).0.into(),
                emoji: icon(folder).1.into(),
            });
        }
        tabs
    });
    ui.set_folder_tabs(ModelRc::new(VecModel::from(tabs)));
    ui.set_folder_all(is_all());
}

/// Fetches the folders once the account is ready.
pub fn load() {
    let me = with_app(|app| app.me_id).unwrap_or(0);
    run(async move { chats::folders(tg(), me).await }, |found| {
        let Ok(mut list) = found else { return };
        let server_order: Vec<i32> = list.iter().map(|f| f.id).collect();
        apply_order(&mut list, &load_order());
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.server_order = server_order;
            state.list = list;
        });
        with_app(|app| app.refresh_dialogs());
    });
}

/// The same for a switch of accounts, with the new one's remembered tab.
pub fn reset(ui: &AppWindow) {
    clear();
    STATE.with(|state| state.borrow_mut().active = load_active());
    refresh_tabs(ui, &[]);
}

/// Forgets everything (sign-out).
pub fn clear() {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.list.clear();
        state.server_order.clear();
    });
}

pub(crate) fn menu_action(index: i32, action: &str) {
    let changed = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let pos = usize::try_from(index.saturating_sub(1)).ok()?;
        if pos >= state.list.len() {
            return None;
        }
        match action {
            "folder-left" if pos > 0 => {
                state.list.swap(pos - 1, pos);
                let ids: Vec<i32> = state.list.iter().map(|f| f.id).collect();
                save_order(&ids);
                Some(())
            }
            "folder-right" if pos + 1 < state.list.len() => {
                state.list.swap(pos, pos + 1);
                let ids: Vec<i32> = state.list.iter().map(|f| f.id).collect();
                save_order(&ids);
                Some(())
            }
            "folder-reset" => {
                let server = state.server_order.clone();
                apply_order(&mut state.list, &server);
                clear_order();
                Some(())
            }
            _ => None,
        }
    });
    if changed.is_some() {
        with_app(|app| app.refresh_dialogs());
    }
}

pub fn wire(window: &AppWindow) {
    window.on_pick_folder(pick);
    // vim's gt / gT: the tabs in a circle, "all chats" first.
    window.on_step_folder(|step| {
        let index = STATE.with(|state| {
            let state = state.borrow();
            let at = state.list.iter().position(|f| f.id == state.active).map_or(0, |i| i as i32 + 1);
            (at + step).rem_euclid(state.list.len() as i32 + 1)
        });
        pick(index);
    });
    window.on_folder_menu(|index, x, y| {
        if index <= 0 {
            return;
        }
        let Some((pos, len)) = STATE.with(|state| {
            let list = &state.borrow().list;
            let pos = usize::try_from(index - 1).ok()?;
            (pos < list.len()).then_some((pos, list.len()))
        }) else {
            return;
        };
        let side = ui().is_some_and(|ui| ui.get_folders_side());
        let (back, forward) = if side { (tr!("Move up"), tr!("Move down")) } else { (tr!("Move left"), tr!("Move right")) };
        let mut items = Vec::new();
        if pos > 0 {
            items.push(crate::context_menu::entry("folder-left", &back, if side { "M5 15l7-7 7 7" } else { "M15 5l-7 7 7 7" }));
        }
        if pos + 1 < len {
            items.push(crate::context_menu::entry("folder-right", &forward, if side { "M5 9l7 7 7-7" } else { "M9 5l7 7-7 7" }));
        }
        items.push(crate::context_menu::entry("folder-reset", &tr!("Reset order"), "M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5"));
        crate::context_menu::show(items, crate::context_menu::MenuTarget::Folder(index), x, y);
    });
}

/// Shows the tab at `index`; 0 is "all chats".
fn pick(index: i32) {
    let changed = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let id = if index <= 0 { 0 } else { state.list.get(index as usize - 1).map_or(0, |f| f.id) };
        let changed = state.active != id;
        state.active = id;
        if changed {
            save_active(id);
        }
        changed
    });
    if changed {
        with_app(|app| app.refresh_dialogs());
        if let Some(ui) = ui() {
            ui.invoke_scroll_dialogs_top();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_follow_the_emoji_then_the_rules() {
        let mut f = folder();
        f.emoticon = Some("⭐\u{fe0f}".into());
        assert!(!icon(&f).0.is_empty());
        f.emoticon = Some("🐱".into());
        assert_eq!(icon(&f), ("", "🐱".to_owned()));
        f.emoticon = None;
        f.contacts = false;
        assert!(icon(&f).0.starts_with("M9 4a4"), "groups only");
    }

    #[test]
    fn reorders_folders_and_keeps_unknown_after() {
        let mk = |id: i32| Folder { id, ..folder() };
        let mut list = vec![mk(1), mk(2), mk(3), mk(4)];
        apply_order(&mut list, &[3, 1]);
        let ids: Vec<i32> = list.iter().map(|f| f.id).collect();
        assert_eq!(ids, vec![3, 1, 2, 4]);
    }

    fn folder() -> Folder {
        Folder {
            id: 2,
            title: "Работа".into(),
            emoticon: None,
            contacts: true,
            non_contacts: false,
            groups: true,
            channels: false,
            bots: false,
            exclude_muted: true,
            exclude_read: false,
            exclude_archived: true,
            include: vec![7],
            exclude: vec![9],
        }
    }

    fn dialog(id: i64, kind: &str) -> DialogRow {
        DialogRow {
            id,
            kind: kind.into(),
            title: String::new(),
            last_text: String::new(),
            last_date: 0,
            last_outgoing: false,
            last_id: 0,
            unread: 0,
            pinned: false,
            archived: false,
            photo_id: None,
            read_outbox: 0,
            read_inbox: 0,
            unread_reactions: 0,
            muted: false,
            contact: false,
            bot: false,
            presence: None,
            can_post: true,
        }
    }

    #[test]
    fn rules_follow_the_webview_build() {
        let f = folder();
        assert!(in_folder(&dialog(1, "group"), &f));
        assert!(!in_folder(&dialog(1, "channel"), &f));
        assert!(!in_folder(&dialog(1, "user"), &f), "not a contact");
        assert!(in_folder(&DialogRow { contact: true, ..dialog(1, "user") }, &f));
        // Listed by hand, whatever the kind or flags
        assert!(in_folder(&DialogRow { muted: true, ..dialog(7, "channel") }, &f));
        // Excluded wins over the kind
        assert!(!in_folder(&dialog(9, "group"), &f));
        assert!(!in_folder(&DialogRow { muted: true, ..dialog(1, "group") }, &f));
        assert!(!in_folder(&DialogRow { archived: true, ..dialog(1, "group") }, &f));
    }
}
